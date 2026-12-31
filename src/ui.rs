use crate::platform::tray;
use crate::worker::{Job, Status};
use crate::workspace::{self, Workspace, hotkey, key_name};
use eframe::egui::{self, Button, Color32 as C, Frame, RichText as Text, Ui};
use pulse::domain::{Hotkey, Key, Modifier};
use std::time::{Duration, Instant};

const BLUE: C = C::from_rgb(136, 184, 255);
const MUTED: C = C::from_rgb(161, 175, 198);
const DARK: C = C::from_rgb(16, 20, 29);
const PANEL: C = C::from_rgb(27, 34, 47);
const RED: C = C::from_rgb(255, 142, 152);
pub fn open() -> eframe::Result {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([946., 646.])
            .with_min_inner_size([912., 635.]),
        ..Default::default()
    };
    eframe::run_native(
        "Pulse  ·  键鼠连点",
        options,
        Box::new(|cc| {
            let ctx = &cc.egui_ctx;
            let mut fonts = egui::FontDefinitions::default();
            let root = std::env::var_os("WINDIR").unwrap_or_else(|| "C:\\Windows".into());
            for file in ["msyh.ttc", "simhei.ttf", "simsun.ttc"] {
                if let Ok(data) =
                    std::fs::read(std::path::Path::new(&root).join("Fonts").join(file))
                {
                    fonts
                        .font_data
                        .insert("cn".into(), egui::FontData::from_owned(data).into());
                    for family in fonts.families.values_mut() {
                        family.push("cn".into())
                    }
                    break;
                }
            }
            ctx.set_fonts(fonts);
            ctx.set_theme(egui::Theme::Dark);
            ctx.set_visuals(egui::Visuals::dark());
            tray::install(cc);
            Ok(Box::new(App::new()))
        }),
    )
}
struct App {
    cfg: Workspace,
    selected: usize,
    job: Option<Job>,
    status: Status,
    dirty: Option<Instant>,
    saved: String,
    readonly: bool,
    writer: std::sync::mpsc::Sender<Option<Workspace>>,
    results: std::sync::mpsc::Receiver<String>,
    thread: Option<std::thread::JoinHandle<()>>,
    pending: usize,
}
impl App {
    fn new() -> Self {
        let mut saved = "本地工作区".to_owned();
        let mut readonly = false;
        let cfg = match workspace::path() {
            Some(p) if p.exists() => match workspace::load(&p) {
                Ok(w) => {
                    saved = "已加载".into();
                    w
                }
                Err(_) => {
                    readonly = true;
                    saved = "原文件异常，已禁止写入".into();
                    workspace::load(&p.with_extension("bak")).unwrap_or_default()
                }
            },
            _ => Workspace::default(),
        };
        let (writer, queue) = std::sync::mpsc::channel::<Option<Workspace>>();
        let (report, results) = std::sync::mpsc::channel();
        let thread = std::thread::spawn(move || {
            while let Ok(Some(data)) = queue.recv() {
                let result = match workspace::path() {
                    Some(p) => match workspace::save(&p, &data) {
                        Ok(()) => "已自动保存".into(),
                        Err(e) => format!("保存失败 {e}"),
                    },
                    None => "保存目录不可用".into(),
                };
                let _ = report.send(result);
            }
        });
        Self {
            writer,
            results,
            thread: Some(thread),
            pending: 0,
            cfg,
            selected: 0,
            job: None,
            status: Status::default(),
            dirty: None,
            saved,
            readonly,
        }
    }
    fn persist(&mut self) {
        if self.readonly || self.dirty.is_none() {
            return;
        }
        self.dirty = None;
        if self.writer.send(Some(self.cfg.clone())).is_ok() {
            self.pending += 1
        } else {
            self.saved = "保存线程不可用".into()
        }
    }
}
impl Drop for App {
    fn drop(&mut self) {
        self.job.take();
        self.persist();
        let _ = self.writer.send(None);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}
fn card() -> Frame {
    Frame::new().fill(PANEL).corner_radius(12).inner_margin(18)
}
fn label(ui: &mut Ui, s: &str) {
    ui.label(Text::new(s).size(14.).color(MUTED));
}
fn choice(ui: &mut Ui, s: &str, yes: bool) -> bool {
    ui.add_sized(
        [74., 32.],
        Button::new(Text::new(s).color(if yes { BLUE } else { C::WHITE }))
            .fill(if yes { C::from_rgb(42, 65, 98) } else { DARK })
            .corner_radius(7),
    )
    .clicked()
}

fn keyboard(ui: &mut Ui, key: &mut Key, output: bool, side: bool) {
    egui::ComboBox::from_id_salt("key")
        .selected_text(key_name(*key))
        .width(96.)
        .show_ui(ui, |ui| {
            if side {
                for k in [Key::Side1, Key::Side2] {
                    ui.selectable_value(key, k, key_name(k));
                }
            }
            if output {
                ui.selectable_value(key, Key::Keyboard(32), "空格");
            }
            for v in (112..=122).chain(65..=90).chain(48..=57).chain(96..=105) {
                let k = Key::Keyboard(v);
                ui.selectable_value(key, k, key_name(k));
            }
        });
}
fn binding(ui: &mut Ui, id: &str, h: &mut Hotkey) {
    ui.push_id(id, |ui| {
        ui.horizontal(|ui| {
            keyboard(ui, &mut h.key, false, id == "toggle");
            for m in [Modifier::Ctrl, Modifier::Alt, Modifier::Shift] {
                let mut yes = h.modifiers.contains(&m);
                if ui.checkbox(&mut yes, format!("{m:?}")).changed() {
                    h.modifiers.retain(|v| *v != m);
                    if yes {
                        h.modifiers.push(m);
                        h.modifiers.sort();
                    }
                }
            }
        })
    });
}
impl eframe::App for App {
    fn ui(&mut self, ui: &mut Ui, _: &mut eframe::Frame) {
        if let Some(j) = &self.job {
            let done = j.done();
            if let Ok(s) = j.latest.lock() {
                self.status = s.clone()
            }
            if done {
                self.job = None
            } else {
                ui.ctx().request_repaint_after(Duration::from_millis(120));
            }
        }
        for msg in self.results.try_iter() {
            self.pending -= 1;
            if self.pending == 0 && self.dirty.is_none() {
                self.saved = msg
            }
        }
        if self.pending > 0 {
            ui.ctx().request_repaint_after(Duration::from_millis(100));
        }
        let armed = self.job.is_some();
        let before = self.cfg.clone();
        egui::CentralPanel::default()
            .frame(Frame::new().fill(DARK).inner_margin(24))
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing = egui::vec2(10., 10.);
                ui.spacing_mut().interact_size.y = 30.;
                ui.horizontal(|ui| {
                    let (rect, _) =
                        ui.allocate_exact_size(egui::vec2(34., 34.), egui::Sense::hover());
                    let a = rect.center();
                    ui.painter().line(
                        vec![
                            (-16., 0.),
                            (-9., 0.),
                            (-5., -12.),
                            (2., 12.),
                            (7., -4.),
                            (10., 0.),
                            (16., 0.),
                        ]
                        .into_iter()
                        .map(|(x, y)| a + egui::vec2(x, y))
                        .collect(),
                        egui::Stroke::new(2.5, BLUE),
                    );
                    ui.label(Text::new("Pulse").strong().size(25.).color(C::WHITE));
                    ui.separator();
                    label(ui, "任务管理");
                    if tray::available() {
                        ui.checkbox(&mut self.cfg.minimize_to_tray, "最小化到托盘");
                        tray::minimize(self.cfg.minimize_to_tray);
                    } else {
                        label(ui, "托盘不可用")
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui
                            .add_enabled(
                                armed,
                                Button::new(Text::new("  全部停止  ").color(RED))
                                    .fill(C::from_rgb(67, 35, 46)),
                            )
                            .clicked()
                            && let Some(j) = &self.job
                        {
                            j.stop()
                        }
                        label(ui, &hotkey(&self.cfg.settings.emergency));
                    });
                });
                ui.add_space(4.);

                ui.horizontal_top(|ui| {
                    card().show(ui, |ui| {
                        ui.vertical(|ui| {
                            ui.set_width(246.);
                            ui.set_min_height(410.);
                            ui.horizontal(|ui| {
                                ui.label(
                                    Text::new(format!("任务列表  ·  {}", self.cfg.tasks.len()))
                                        .size(16.)
                                        .strong(),
                                );
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        if ui
                                            .add_enabled(
                                                !armed && self.cfg.tasks.len() < 16,
                                                Button::new("+  新建"),
                                            )
                                            .clicked()
                                        {
                                            self.cfg.add();
                                            self.selected = self.cfg.tasks.len() - 1;
                                        }
                                    },
                                );
                            });
                            ui.separator();
                            egui::ScrollArea::vertical()
                                .max_height(273.)
                                .show(ui, |ui| {
                                    for (i, t) in self.cfg.tasks.iter().enumerate() {
                                        let row = self.status.rows.get(i);
                                        let state = row.map_or("待命", |r| r.state);
                                        let fill = if i == self.selected {
                                            C::from_rgb(40, 63, 97)
                                        } else {
                                            DARK
                                        };
                                        let text = format!(
                                            "{}   ·   {}\n{}    {}    {} 次",
                                            t.name.chars().take(10).collect::<String>(),
                                            hotkey(&t.toggle),
                                            key_name(t.plan.button),
                                            state,
                                            row.map_or(0, |r| r.count)
                                        );
                                        if ui
                                            .add(
                                                Button::new(Text::new(text).size(14.).color(
                                                    if i == self.selected {
                                                        BLUE
                                                    } else {
                                                        C::WHITE
                                                    },
                                                ))
                                                .min_size(egui::vec2(238., 59.))
                                                .fill(fill)
                                                .corner_radius(8),
                                            )
                                            .clicked()
                                        {
                                            self.selected = i
                                        }
                                    }
                                });
                        })
                    });
                    let width = ui.available_width() - 36.;
                    card().show(ui, |ui| {
                        ui.vertical(|ui| {
                            ui.set_width(width);
                            ui.set_min_height(410.);
                            ui.add_enabled_ui(!armed, |ui| {
                                ui.horizontal(|ui| {
                                    ui.label(Text::new("任务设置").size(16.).strong());
                                    ui.add(
                                        egui::TextEdit::singleline(
                                            &mut self.cfg.tasks[self.selected].name,
                                        )
                                        .char_limit(30)
                                        .desired_width(206.),
                                    );
                                    if ui
                                        .add_enabled(
                                            self.cfg.tasks.len() > 1,
                                            Button::new(Text::new("移除任务").color(RED)),
                                        )
                                        .clicked()
                                    {
                                        self.cfg.tasks.remove(self.selected);
                                        self.selected = self.selected.saturating_sub(1);
                                    }
                                });
                                ui.separator();
                                let task = &mut self.cfg.tasks[self.selected];
                                let plan = &mut task.plan;
                                egui::Grid::new("editor")
                                    .spacing([20., 10.])
                                    .min_col_width(80.)
                                    .show(ui, |ui| {
                                        label(ui, "输出按键");
                                        ui.horizontal(|ui| {
                                            for (k, name) in [
                                                (Key::Left, "左键"),
                                                (Key::Right, "右键"),
                                                (Key::Middle, "中键"),
                                            ] {
                                                if choice(ui, name, plan.button == k) {
                                                    plan.button = k
                                                }
                                            }
                                            if matches!(
                                                plan.button,
                                                Key::Keyboard(_) | Key::Side1 | Key::Side2
                                            ) {
                                                keyboard(ui, &mut plan.button, true, true)
                                            } else if choice(ui, "键盘/侧键", false) {
                                                plan.button = Key::Keyboard(32)
                                            }
                                        });
                                        ui.end_row();
                                        label(ui, "执行间隔");
                                        ui.horizontal(|ui| {
                                            ui.add(
                                                egui::DragValue::new(&mut plan.interval_ms)
                                                    .range(10..=60000)
                                                    .suffix(" ms"),
                                            );
                                            label(
                                                ui,
                                                &format!(
                                                    "约 {:.2} 次 / 秒",
                                                    1000. / plan.interval_ms as f64
                                                ),
                                            );
                                        });
                                        ui.end_row();
                                        label(ui, "按下时长");
                                        ui.horizontal(|ui| {
                                            ui.add(
                                                egui::DragValue::new(&mut plan.hold_ms)
                                                    .range(0..=59999)
                                                    .suffix(" ms"),
                                            );
                                            label(ui, "0 表示即时松开，时长须小于间隔");
                                        });
                                        ui.end_row();
                                        label(ui, "执行上限");
                                        ui.horizontal(|ui| {
                                            if choice(ui, "定次", plan.count.is_some()) {
                                                plan.duration_ms = None;
                                                plan.count.get_or_insert(10);
                                            }
                                            if choice(ui, "定时", plan.duration_ms.is_some()) {
                                                plan.count = None;
                                                plan.duration_ms.get_or_insert(5000);
                                            }
                                            if choice(
                                                ui,
                                                "无限",
                                                plan.count.is_none() && plan.duration_ms.is_none(),
                                            ) {
                                                plan.duration_ms = None;
                                                plan.count = None
                                            }
                                            if let Some(d) = &mut plan.duration_ms {
                                                ui.add(
                                                    egui::DragValue::new(d)
                                                        .range(1..=86400000)
                                                        .suffix(" ms"),
                                                );
                                            }
                                            if let Some(n) = &mut plan.count {
                                                ui.add(
                                                    egui::DragValue::new(n)
                                                        .range(1..=1000000)
                                                        .suffix(" 次"),
                                                );
                                            }
                                        });
                                        ui.end_row();
                                        label(ui, "触发方式");
                                        ui.horizontal(|ui| {
                                            if choice(ui, "切换", !task.while_held) {
                                                task.while_held = false
                                            }
                                            if choice(ui, "按住", task.while_held) {
                                                task.while_held = true
                                            }
                                            label(
                                                ui,
                                                if task.while_held {
                                                    "松开即停止"
                                                } else {
                                                    "再按一次停止"
                                                },
                                            );
                                        });
                                        ui.end_row();
                                        label(ui, "启动 / 停止");
                                        binding(ui, "toggle", &mut task.toggle);
                                        ui.end_row();
                                        label(ui, "暂停 / 恢复");
                                        binding(ui, "pause", &mut self.cfg.settings.pause);
                                        ui.end_row();
                                        label(ui, "全局急停");
                                        binding(ui, "stop", &mut self.cfg.settings.emergency);
                                        ui.end_row();
                                    });
                            });
                            if let Some(row) = self.status.rows.get(self.selected) {
                                label(
                                    ui,
                                    &format!(
                                        "{}   ·   已执行 {} 次   ·   跳过 {} 次  {}",
                                        row.state,
                                        row.count,
                                        row.skipped,
                                        row.remaining
                                            .map(|d| format!("剩余 {:.1} 秒", d.as_secs_f32()))
                                            .unwrap_or_default()
                                    ),
                                )
                            } else {
                                label(ui, "暂停和急停热键对所有任务生效")
                            }
                        })
                    });
                });
                if before != self.cfg {
                    self.status = Status::default();
                    if !self.readonly {
                        self.dirty = Some(Instant::now());
                        self.saved = "等待保存".into();
                    }
                }
                let valid = self.cfg.validate();
                let msg = if let Err(e) = &valid {
                    e.as_str()
                } else if self.status.message.is_empty() {
                    "启用后切到目标窗口，按任务热键开始。失焦后需手动恢复。"
                } else {
                    &self.status.message
                };
                ui.horizontal(|ui| {
                    if ui
                        .add_enabled(
                            valid.is_ok() && !armed,
                            Button::new(
                                Text::new(if armed {
                                    "热键已启用"
                                } else {
                                    "启用全部热键"
                                })
                                .size(16.)
                                .strong()
                                .color(DARK),
                            )
                            .fill(BLUE)
                            .min_size(egui::vec2(155., 42.)),
                        )
                        .clicked()
                    {
                        self.job = Some(Job::arm(self.cfg.clone(), ui.ctx().clone()));
                    }
                    ui.add(
                        egui::Label::new(Text::new(msg).size(14.).color(if valid.is_err() {
                            RED
                        } else {
                            C::WHITE
                        }))
                        .truncate(),
                    )
                    .on_hover_text(msg);
                });
                label(ui, &self.saved);
            });
        if let Some(at) = self.dirty {
            if at.elapsed() >= Duration::from_millis(450) {
                self.persist();
                ui.ctx().request_repaint()
            } else {
                ui.ctx().request_repaint_after(Duration::from_millis(460));
            }
        }
    }
}

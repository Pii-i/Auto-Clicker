use crate::platform::{capture, targets};
use crate::platform::{startup, tray};
use crate::worker::{Job, Status};
use crate::workspace::{self, Workspace, hotkey, key_name};
use eframe::egui::{self, Button, Color32 as C, Frame, RichText as Text, Ui};
use pulse::domain::{Hotkey, Key, Modifier};
use std::time::{Duration, Instant};
#[cfg(test)]
mod tests;

const BLUE: C = C::from_rgb(136, 184, 255);
const MUTED: C = C::from_rgb(161, 175, 198);
const DARK: C = C::from_rgb(16, 20, 29);
const PANEL: C = C::from_rgb(27, 34, 47);
const RED: C = C::from_rgb(255, 142, 152);
pub fn open() -> eframe::Result {
    if tray::restore_existing() {
        return Ok(());
    }
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_icon(tray::icon())
            .with_inner_size([982., 692.])
            .with_min_inner_size([936., 674.]),
        ..Default::default()
    };
    eframe::run_native(
        tray::TITLE,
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
    autostart: bool,
    startup_error: Option<String>,
    validation: Result<(), String>,
    editor: Option<crate::editor::Editor>,
    recording: Option<(&'static str, usize)>,
    windows: Option<Vec<targets::Candidate>>,
    filter: String,
    show_log: bool,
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
    fn dialogs(&mut self, ctx: &egui::Context) {
        if self.recording.is_some() {
            let dialog = egui::Modal::new(egui::Id::unique("capture")).show(ctx, |ui| {
                ui.set_width(380.);
                ui.heading("按下要使用的快捷键");
                label(ui, "支持字母、数字、F1 至 F11。任务可使用鼠标侧键。");
                label(ui, "按住模式只支持单键。Esc 取消。");
                if ui.button("取消录入").clicked() {
                    ui.close()
                }
            });
            if dialog.should_close() {
                capture::cancel();
                self.recording = None
            }
        }
        if let Some(windows) = &mut self.windows {
            let dialog = egui::Modal::new(egui::Id::unique("targets")).show(ctx, |ui| {
                ui.set_width(650.);
                ui.heading("选择目标窗口");
                label(
                    ui,
                    "按程序匹配完整路径，按窗口还需标题完全相同。只有目标在前台时才会执行。",
                );
                ui.horizontal(|ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut self.filter)
                            .hint_text("搜索程序名、标题或 PID")
                            .desired_width(430.),
                    );
                    if ui.button("刷新").clicked() {
                        *windows = targets::list()
                    }
                    if ui.button("取消").clicked() {
                        ui.close()
                    }
                });
                let query = self.filter.trim().to_lowercase();
                egui::ScrollArea::vertical()
                    .max_height(350.)
                    .show(ui, |ui| {
                        let mut found = false;
                        for (i, item) in windows.iter().enumerate() {
                            let title = format!("{}  ·  {}", item.pid, item.rule.label());
                            if !title.to_lowercase().contains(&query) {
                                continue;
                            }
                            found = true;
                            ui.push_id(i, |ui| {
                                ui.horizontal(|ui| {
                                    ui.add_sized([430., 32.], egui::Label::new(&title).truncate())
                                        .on_hover_text(format!("{}\n{}", title, item.rule.path));
                                    for (exact, label) in [(false, "按程序"), (true, "按窗口")]
                                    {
                                        if ui.button(label).clicked() {
                                            let mut rule = item.rule.clone();
                                            if !exact {
                                                rule.title = None
                                            }
                                            self.cfg.tasks[self.selected].target = Some(rule);
                                            ui.close_kind(egui::UiKind::Modal);
                                        }
                                    }
                                })
                            });
                        }
                        if !found {
                            label(ui, "没有可匹配的窗口。打开目标后点击刷新。")
                        }
                    });
            });
            if dialog.should_close() {
                self.windows = None;
            }
        }
    }
    fn new() -> Self {
        let mut app = Self::from_path(workspace::path());
        tray::hide_on_close(app.cfg.minimize_to_tray);
        match startup::enabled() {
            Ok(value) => app.autostart = value,
            Err(e) => app.startup_error = Some(format!("无法读取开机自启动设置：{e}")),
        }
        app
    }
    fn from_path(path: Option<std::path::PathBuf>) -> Self {
        let mut saved = "本地工作区".to_owned();
        let mut readonly = false;
        let cfg = match &path {
            Some(p) if p.exists() => match workspace::load(p) {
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
                let result = match &path {
                    Some(p) => match workspace::save(p, &data) {
                        Ok(()) => "已自动保存".into(),
                        Err(e) => format!("保存失败 {e}"),
                    },
                    None => "保存目录不可用".into(),
                };
                let _ = report.send(result);
            }
        });
        Self {
            autostart: false,
            startup_error: None,
            validation: cfg.validate(),
            recording: None,
            editor: None,
            windows: None,
            filter: String::new(),
            show_log: false,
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
fn binding(
    ui: &mut Ui,
    id: &'static str,
    h: &mut Hotkey,
    index: usize,
    recording: &mut Option<(&'static str, usize)>,
) {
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
            if ui.button(Text::new("录入").color(BLUE)).clicked() {
                *recording = Some((id, index));
                capture::start();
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
        if let Some((kind, i)) = self.recording {
            ui.ctx().request_repaint_after(Duration::from_millis(40));
            if let Some(result) = capture::take() {
                self.recording = None;
                match result {
                    Ok(key) => {
                        let mut candidate = self.cfg.clone();
                        match kind {
                            "toggle" => candidate.tasks[i].toggle = key,
                            "pause" => candidate.settings.pause = key,
                            _ => candidate.settings.emergency = key,
                        }
                        match candidate.validate() {
                            Ok(()) => self.cfg = candidate,
                            Err(msg) => self.status.message = msg,
                        }
                    }
                    Err(msg) => self.status.message = msg.into(),
                }
            }
        }
        egui::CentralPanel::default()
            .frame(Frame::new().fill(DARK).inner_margin(24))
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing = egui::vec2(10., 8.);
                ui.spacing_mut().interact_size.y = 30.;
                if let Some(editor) = &mut self.editor {
                    if let Some(exit) = editor.show(ui, &mut self.cfg, self.selected) {
                        self.editor = None;
                        if !matches!(exit, crate::editor::Exit::Discard) {
                            self.validation = self.cfg.validate();
                            self.status = Status {
                                logs: self.status.logs.clone(),
                                ..Default::default()
                            };
                            if !self.readonly {
                                self.dirty = Some(Instant::now());
                                self.saved = "等待保存".into();
                            }
                        }
                        ui.ctx().request_repaint();
                    }
                    return;
                }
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
                    if ui
                        .add_enabled(!armed, Button::new(Text::new("宏编辑器").color(BLUE)))
                        .clicked()
                    {
                        self.editor = Some(crate::editor::Editor::new(&self.cfg, self.selected));
                    }
                    if ui.selectable_label(self.show_log, "运行日志").clicked() {
                        self.show_log = !self.show_log
                    }
                    if tray::available() {
                        ui.checkbox(&mut self.cfg.minimize_to_tray, "关闭到托盘")
                            .on_hover_text("点击 × 隐藏到蓝色波形图标，点击 − 最小化到任务栏。找不到托盘图标时可重新打开 Pulse 恢复窗口。");
                        tray::hide_on_close(self.cfg.minimize_to_tray);
                    } else {
                        label(ui, "托盘不可用")
                    }
                    let mut requested=self.autostart;
                    if ui.checkbox(&mut requested,"开机自启动")
                        .on_hover_text("当前用户登录 Windows 时打开 Pulse，不自动启用热键或执行任务")
                        .changed(){
                        match startup::set(requested){
                            Ok(actual)=>{self.autostart=actual;self.startup_error=None;}
                            Err(e)=>self.startup_error=Some(format!("设置开机自启动失败：{e}")),
                        }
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
                            ui.set_min_height(456.);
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
                                .id_salt("task-list")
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
                                            if t.actions.is_some() {
                                                "宏".into()
                                            } else {
                                                key_name(t.plan.button)
                                            },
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
                            ui.separator();
                            ui.add_enabled_ui(!armed, |ui| {
                                ui.horizontal(|ui| {
                                    let i = self.selected;
                                    let n = self.cfg.tasks.len();
                                    if ui.add_enabled(n < 16, Button::new(" 复制 ")).clicked() {
                                        self.selected = self.cfg.duplicate(i);
                                    }
                                    if ui.add_enabled(i > 0, Button::new(" 上移 ")).clicked() {
                                        self.cfg.tasks.swap(i, i - 1);
                                        self.selected -= 1;
                                    }
                                    if ui.add_enabled(i + 1 < n, Button::new(" 下移 ")).clicked()
                                    {
                                        self.cfg.tasks.swap(i, i + 1);
                                        self.selected += 1;
                                    }
                                })
                            });
                            ui.add_space(6.);
                            let task = &self.cfg.tasks[self.selected];
                            let row = self.status.rows.get(self.selected);
                            let live = row.is_some_and(|r| {
                                matches!(r.state, "运行" | "倒计时" | "暂停" | "失焦保护")
                            });
                            Frame::new()
                                .fill(DARK)
                                .corner_radius(8)
                                .inner_margin(12)
                                .show(ui, |ui| {
                                    ui.set_width(220.);
                                    ui.horizontal(|ui| {
                                        label(ui, if live { "近一秒" } else { "末次采样" });
                                        let cps = row
                                            .map_or_else(|| "—".to_owned(), |r| r.cps.to_string());
                                        ui.label(
                                            Text::new(if task.actions.is_some() {
                                                format!("{cps} 轮/秒")
                                            } else {
                                                format!("{cps} CPS")
                                            })
                                            .strong()
                                            .color(BLUE)
                                            .size(20.),
                                        );
                                    });
                                    label(
                                        ui,
                                        &if task.actions.is_some() {
                                            format!("轮间等待 {} ms", task.plan.interval_ms)
                                        } else {
                                            format!(
                                                "计划 {:.2} 次 / 秒",
                                                1000.0 / task.timing().interval_ms as f64
                                            )
                                        },
                                    );
                                });
                        })
                    });
                    let width = ui.available_width() - 36.;
                    card().show(ui, |ui| {
                        ui.vertical(|ui| {
                            ui.set_width(width);
                            ui.set_min_height(456.);
                            if self.show_log {
                                ui.horizontal(|ui| {
                                    ui.label(Text::new("运行日志").strong().size(17.));
                                    label(ui, "本次启用 · 最新事件在前");
                                    if ui.button("返回设置").clicked() {
                                        self.show_log = false
                                    }
                                });
                                ui.separator();
                                if self.status.logs.is_empty() {
                                    label(ui, "还没有事件。启用热键后会在这里显示任务状态和异常。")
                                }
                                egui::ScrollArea::vertical()
                                    .id_salt("run-log")
                                    .max_height(392.)
                                    .show(ui, |ui| {
                                        for line in self.status.logs.iter().rev() {
                                            ui.label(line);
                                        }
                                    });
                                return;
                            }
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
                                            self.cfg.tasks.len() > 1
                                                && !self.cfg.referenced(self.selected),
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
                                    .spacing([18., 6.])
                                    .min_col_width(80.)
                                    .show(ui, |ui| {
                                        label(ui, "目标窗口");
                                        ui.horizontal(|ui| {
                                            let name = task.target.as_ref().map_or_else(
                                                || "触发时的前台窗口".into(),
                                                |t| t.label(),
                                            );
                                            if ui.button("选择窗口").clicked() {
                                                self.filter.clear();
                                                self.windows = Some(targets::list());
                                            }
                                            if task.target.is_some() && ui.button("清除").clicked()
                                            {
                                                task.target = None
                                            }
                                            ui.add_sized(
                                                [260., 28.],
                                                egui::Label::new(Text::new(&name).color(BLUE))
                                                    .truncate(),
                                            )
                                            .on_hover_text(name);
                                        });
                                        ui.end_row();
                                        if let Some(actions) = &task.actions {
                                            label(ui, "宏动作");
                                            ui.horizontal(|ui| {
                                                ui.label(
                                                    Text::new(format!(
                                                        "{} 个顶层动作",
                                                        actions.len()
                                                    ))
                                                    .color(BLUE),
                                                );
                                                label(ui, "从顶部宏编辑器修改，按完整轮次计数");
                                            });
                                        } else {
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
                                        }
                                        ui.end_row();
                                        label(
                                            ui,
                                            if task.actions.is_some() {
                                                "轮间等待"
                                            } else {
                                                "执行间隔"
                                            },
                                        );
                                        ui.horizontal(|ui| {
                                            ui.add(
                                                egui::DragValue::new(&mut plan.interval_ms)
                                                    .range(10..=60000)
                                                    .suffix(" ms"),
                                            );
                                            if task.actions.is_none() {
                                                label(
                                                    ui,
                                                    &format!(
                                                        "约 {:.2} 次 / 秒",
                                                        1000.
                                                            / crate::workspace::mouse_timing(
                                                                *plan,
                                                                task.game_mode
                                                            )
                                                            .interval_ms
                                                                as f64
                                                    ),
                                                );
                                            }
                                        });
                                        ui.end_row();
                                        if task.actions.is_none() {
                                            if !matches!(plan.button, Key::Keyboard(_)) {
                                                label(ui, "鼠标模式");
                                                ui.horizontal(|ui| {
                                                    ui.checkbox(
                                                        &mut task.game_mode,
                                                        "游戏兼容模式",
                                                    );
                                                    if task.game_mode {
                                                        label(
                                                            ui,
                                                            &format!(
                                                                "实际间隔 {} ms（最低 80 ms）",
                                                                crate::workspace::game_interval(
                                                                    plan.interval_ms
                                                                )
                                                            ),
                                                        );
                                                    }
                                                });
                                                ui.end_row();
                                            }
                                            label(ui, "按下时长");
                                            ui.horizontal(|ui| {
                                                if task.game_mode
                                                    && !matches!(plan.button, Key::Keyboard(_))
                                                {
                                                    label(ui, "40 ms · 分开发送按下和松开");
                                                } else {
                                                    ui.add(
                                                        egui::DragValue::new(&mut plan.hold_ms)
                                                            .range(0..=59999)
                                                            .suffix(" ms"),
                                                    );
                                                    label(ui, "0 表示即时松开，时长须小于间隔");
                                                }
                                            });
                                            ui.end_row();
                                        }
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
                                                    "松开即停"
                                                } else {
                                                    "再按停止"
                                                },
                                            );
                                        });
                                        ui.end_row();
                                        label(ui, "启动延迟");
                                        ui.horizontal(|ui| {
                                            let mut delay = task
                                                .delay_ms
                                                .unwrap_or(if task.while_held { 0 } else { 300 });
                                            if ui
                                                .add(
                                                    egui::DragValue::new(&mut delay)
                                                        .range(0..=3600000)
                                                        .suffix(" ms"),
                                                )
                                                .changed()
                                            {
                                                task.delay_ms = Some(delay)
                                            }
                                            if ui.small_button("默认").clicked() {
                                                task.delay_ms = None
                                            }
                                            label(ui, "每次启动仅等待一次");
                                        });
                                        ui.end_row();
                                        label(ui, "启动 / 停止");
                                        binding(
                                            ui,
                                            "toggle",
                                            &mut task.toggle,
                                            self.selected,
                                            &mut self.recording,
                                        );
                                        ui.end_row();
                                        label(ui, "暂停 / 恢复");
                                        binding(
                                            ui,
                                            "pause",
                                            &mut self.cfg.settings.pause,
                                            self.selected,
                                            &mut self.recording,
                                        );
                                        ui.end_row();
                                        label(ui, "全局急停");
                                        binding(
                                            ui,
                                            "stop",
                                            &mut self.cfg.settings.emergency,
                                            self.selected,
                                            &mut self.recording,
                                        );
                                        ui.end_row();
                                    });
                            });
                            if let Some(row) = self.status.rows.get(self.selected) {
                                label(
                                    ui,
                                    &format!(
                                        "{}   ·   已执行 {} 次   ·   跳过 {} 次   {}",
                                        row.state,
                                        row.count,
                                        row.skipped,
                                        if !row.countdown.is_zero() {
                                            format!("{:.2} 秒后启动", row.countdown.as_secs_f32())
                                        } else {
                                            row.remaining
                                                .map(|d| format!("剩余 {:.1} 秒", d.as_secs_f32()))
                                                .unwrap_or_default()
                                        }
                                    ),
                                )
                            } else {
                                label(ui, "暂停和急停热键对所有任务生效")
                            }
                        })
                    });
                });
                self.dialogs(ui.ctx());
                if before != self.cfg {
                    self.validation = self.cfg.validate();
                    if !armed {
                        self.status = Status {
                            logs: self.status.logs.clone(),
                            ..Default::default()
                        };
                    }
                    if !self.readonly {
                        self.dirty = Some(Instant::now());
                        self.saved = "等待保存".into();
                    }
                }
                let valid = &self.validation;
                let msg = if let Err(e) = valid {
                    e.as_str()
                } else if self.status.message.is_empty() {
                    "启用后切到目标窗口，按任务热键开始。失焦后需手动恢复。"
                } else {
                    &self.status.message
                };
                ui.horizontal(|ui| {
                    if ui
                        .add_enabled(
                            valid.is_ok()
                                && !armed
                                && self.editor.is_none()
                                && self.recording.is_none()
                                && self.windows.is_none(),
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
                if let Some(message)=&self.startup_error {
                    ui.colored_label(RED,message);
                }else{
                    label(ui, &self.saved);
                }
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

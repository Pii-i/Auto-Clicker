use crate::platform::{capture, targets};
use crate::platform::{startup, tray};
use crate::worker::{Job, Status};
use crate::workspace::{self, Workspace, hotkey, key_name};
use eframe::egui::{self, Button, Color32 as C, Frame, RichText as Text, Ui};
use pulse::domain::{Hotkey, Key, Modifier};
use std::time::{Duration, Instant};
#[cfg(test)]
mod tests;

pub(crate) mod style;
use style::*;
const BLUE: C = C::from_rgb(32, 87, 98);
const MUTED: C = C::from_rgb(65, 91, 99);
const BACKGROUND: C = C::from_rgb(179, 224, 219);
const RED: C = C::from_rgb(158, 49, 36);
pub fn open() -> eframe::Result {
    if tray::restore_existing() {
        return Ok(());
    }
    let mut options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_icon(tray::icon())
            .with_inner_size([760., 640.])
            .with_min_inner_size([760., 560.]),
        ..Default::default()
    };
    options.glow_options.vsync = true;
    eframe::run_native(
        tray::TITLE,
        options,
        Box::new(|cc| {
            let ctx = &cc.egui_ctx;
            fonts(ctx);
            theme(ctx);
            tray::install(cc);
            Ok(Box::new(App::new()))
        }),
    )
}
struct App {
    logo: Option<egui::TextureHandle>,
    player: Option<crate::sound::Player>,
    sounds: bool,
    leave: Option<bool>,
    tab_at: Instant,
    added: Option<(u64, Instant)>,
    removed: Option<(egui::Rect, String, Instant)>,
    counts: Vec<u32>,
    pulse: Option<Instant>,

    autostart: bool,
    startup_error: Option<String>,
    validation: Result<(), String>,
    editor: Option<crate::editor::Editor>,
    recording: Option<(&'static str, usize)>,
    windows: Option<Vec<targets::Candidate>>,
    filter: String,
    show_log: bool,
    cfg: Workspace,
    validated: Workspace,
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
                if ui.pop("取消录入").clicked() {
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
                    if ui.pop("刷新").clicked() {
                        *windows = targets::list()
                    }
                    if ui.pop("取消").clicked() {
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
                                        if ui.pop(label).clicked() {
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
        app.player = Some(crate::sound::Player::new());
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
            logo: None,
            player: None,
            sounds: false,
            leave: None,
            tab_at: Instant::now() - Duration::from_secs(1),
            added: None,
            removed: None,
            counts: vec![],
            pulse: None,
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
            validated: cfg.clone(),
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
    Frame::new()
        .fill(PAPER)
        .stroke(egui::Stroke::new(2., INK))
        .corner_radius(16)
        .inner_margin(9)
}
fn label(ui: &mut Ui, s: &str) {
    ui.label(Text::new(s).size(14.).color(MUTED));
}
fn choice(ui: &mut Ui, s: &str, yes: bool) -> bool {
    ui.pop_enabled(
        true,
        Button::new(Text::new(s).color(INK))
            .fill(if yes { GOLD } else { SOFT })
            .stroke(if yes {
                egui::Stroke::new(1.5, INK)
            } else {
                egui::Stroke::NONE
            }),
    )
    .clicked()
}
fn keyboard(ui: &mut Ui, key: &mut Key, output: bool, side: bool) {
    egui::ComboBox::from_id_salt("key")
        .selected_text(key_name(*key))
        .width(69.)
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
fn binding(ui: &mut Ui, id: &'static str, h: &mut Hotkey) {
    ui.push_id(id, |ui| {
        ui.horizontal(|ui| {
            keyboard(ui, &mut h.key, false, id == "toggle");
            for m in [Modifier::Ctrl, Modifier::Alt, Modifier::Shift] {
                let yes = h.modifiers.contains(&m);
                if choice(ui, &format!("{m:?}"), yes) {
                    h.modifiers.retain(|v| *v != m);
                    if !yes {
                        h.modifiers.push(m);
                        h.modifiers.sort();
                    }
                }
            }
        });
    });
}
impl eframe::App for App {
    fn ui(&mut self, ui: &mut Ui, _: &mut eframe::Frame) {
        let had_job = self.job.is_some();
        if let Some(j) = &self.job {
            let done = j.done();
            if let Ok(s) = j.latest.try_lock() {
                self.status.clone_from(&s)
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
        // Task controls are locked while armed. Preferences remain editable.
        let preferences = (self.cfg.minimize_to_tray, self.cfg.sound.clone());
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
        if had_job {
            let changed = self
                .status
                .rows
                .iter()
                .enumerate()
                .any(|(i, r)| r.count > self.counts.get(i).copied().unwrap_or(0));
            self.counts.clear();
            self.counts.extend(self.status.rows.iter().map(|r| r.count));
            if changed {
                if self
                    .pulse
                    .is_none_or(|at| at.elapsed() >= FEEDBACK_FRAME * 2)
                {
                    self.pulse = Some(Instant::now());
                }
                if let Some(p) = &mut self.player {
                    p.play(&self.cfg.sound, true)
                }
            }
        }
        egui::CentralPanel::default()
            .frame(Frame::new().fill(BACKGROUND).inner_margin(12))
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing = egui::vec2(6., 6.);

                ui.spacing_mut().interact_size.y = 27.;

                self.header(ui, armed);
                ui.add_space(4.);

                let t = progress(ui, self.tab_at, 200.);

                let h = ui.available_height() - if self.editor.is_some() { 30. } else { 66. };

                let rect = egui::Rect::from_min_size(
                    ui.next_widget_position(),
                    egui::vec2(ui.available_width(), h),
                );

                ui.scope_builder(egui::UiBuilder::new().max_rect(rect), |ui| {
                    tab_content(ui, t, |ui| {
                        ui.set_clip_rect(rect.expand(2.));

                        if let Some(e) = &mut self.editor {
                            if e.show(ui, &mut self.cfg, self.selected).is_some() {
                                self.navigate(false);
                            }
                        } else if self.show_log {
                            card().show(ui, |ui| {
                                ui.set_min_size(rect.size() - egui::vec2(22., 22.));
                                self.log(ui);
                            });
                        } else {
                            self.task_panel(ui, armed, h);
                        }
                    })
                });

                ui.advance_cursor_after_rect(rect);

                self.sound_dialog(ui.ctx());

                self.leave_dialog(ui);
                self.dialogs(ui.ctx());
                // Copy large macro trees on edits only, never for an animation-only pass.
                let edited = !armed
                    && (self.validated.tasks != self.cfg.tasks
                        || self.validated.settings != self.cfg.settings);
                if edited {
                    self.validation = self.cfg.validate();
                    self.validated.clone_from(&self.cfg);
                    self.status = Status {
                        logs: self.status.logs.clone(),
                        ..Default::default()
                    };
                }
                if !self.readonly
                    && (edited
                        || preferences.0 != self.cfg.minimize_to_tray
                        || preferences.1 != self.cfg.sound)
                {
                    self.dirty = Some(Instant::now());
                    self.saved = "等待保存".into();
                }
                let save_status = |ui: &mut Ui| {
                    let (message, color) = self
                        .startup_error
                        .as_ref()
                        .map_or((&self.saved, MUTED), |e| (e, RED));
                    ui.add(egui::Label::new(Text::new(message).size(12.).color(color)).truncate())
                        .on_hover_text(message);
                };
                let valid = &self.validation;
                let msg = if let Err(e) = valid {
                    e.as_str()
                } else if self.status.message.is_empty() {
                    "启用后切到目标窗口，按任务热键开始。"
                } else {
                    &self.status.message
                };
                if self.editor.is_none() {
                    let width = ui.available_width();
                    let face = egui::Rect::from_min_size(
                        ui.next_widget_position(),
                        egui::vec2(width, 55.),
                    );
                    shell(ui.painter(), face, 28, 4.);
                    let inside = face.shrink2(egui::vec2(7., 6.5));
                    ui.scope_builder(
                        egui::UiBuilder::new()
                            .max_rect(inside)
                            .layout(egui::Layout::left_to_right(egui::Align::Center)),
                        |ui| {
                            let can = valid.is_ok()
                                && self.recording.is_none()
                                && self.windows.is_none()
                                && self.editor.is_none();
                            if run_button(
                                ui,
                                armed,
                                armed && self.status.rows.iter().any(|r| r.state == "运行"),
                                can,
                            ) {
                                if let Some(j) = &self.job {
                                    j.stop()
                                } else {
                                    self.counts.clear();
                                    self.pulse = None;
                                    self.job = Some(Job::arm(self.cfg.clone(), ui.ctx().clone()));
                                }
                            }
                            ui.separator();
                            let status_width = ui.available_width() - 258.;
                            ui.allocate_ui_with_layout(
                                egui::vec2(status_width, 39.),
                                egui::Layout::top_down(egui::Align::Min),
                                |ui| {
                                    ui.set_width(status_width);
                                    ui.add_space(3.);
                                    ui.spacing_mut().item_spacing.y = 2.;
                                    ui.add(
                                        egui::Label::new(
                                            Text::new(msg).size(13.).color(if valid.is_err() {
                                                RED
                                            } else {
                                                INK
                                            }),
                                        )
                                        .truncate(),
                                    )
                                    .on_hover_text(msg);
                                    save_status(ui);
                                },
                            );
                            ui.separator();
                            meter(
                                ui,
                                &self.cfg.tasks[self.selected].plan,
                                self.status.rows.get(self.selected),
                            );
                        },
                    );
                    ui.advance_cursor_after_rect(face);
                } else {
                    save_status(ui);
                }
            });
        if take_signal(ui)
            && let Some(p) = &mut self.player
        {
            p.play(&self.cfg.sound, false)
        }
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
impl App {
    fn header(&mut self, ui: &mut Ui, armed: bool) {
        ui.horizontal(|ui| {
            brand(ui, &mut self.logo);

            let trial = self.editor.as_ref().is_some_and(|e| e.trial().is_some());

            let current = if self.editor.is_some() {
                1
            } else if self.show_log {
                2
            } else {
                0
            };

            for (i, title) in ["任务管理", "宏编辑器", "运行日志"].iter().enumerate() {
                if ui
                    .pop_enabled(
                        !trial && (i != 1 || !armed),
                        Button::new(style::title(ui, *title, 14.))
                            .min_size(egui::vec2(72., 32.))
                            .fill(if current == i { PAPER } else { C::TRANSPARENT })
                            .stroke(if current == i {
                                egui::Stroke::new(2., INK)
                            } else {
                                egui::Stroke::NONE
                            }),
                    )
                    .clicked()
                    && i != current
                {
                    if i == 1 {
                        self.editor = Some(crate::editor::Editor::new(&self.cfg, self.selected));
                        self.show_log = false;
                        self.tab_at = Instant::now();
                    } else if self.editor.as_ref().is_some_and(|e| e.modified()) {
                        self.leave = Some(i == 2)
                    } else {
                        self.navigate(i == 2)
                    }
                }
            }

            if ui
                .pop_enabled(
                    true,
                    Button::new(title(ui, "音效", 13.))
                        .fill(PAPER)
                        .stroke(egui::Stroke::new(1.7, INK)),
                )
                .clicked()
            {
                self.sounds = true
            }

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .pop_enabled(
                        armed || trial,
                        Button::new(title(ui, "全部停止", 14.))
                            .stroke(egui::Stroke::new(2., INK))
                            .fill(PINK)
                            .min_size(egui::vec2(80., 32.)),
                    )
                    .on_hover_text(hotkey(&self.cfg.settings.emergency))
                    .clicked()
                    && let Some(j) = self
                        .job
                        .as_ref()
                        .or_else(|| self.editor.as_ref().and_then(|e| e.trial()))
                {
                    j.stop()
                }

                let available = tray::available();
                let tray_toggle = ui.add_enabled(
                    available,
                    egui::Checkbox::new(&mut self.cfg.minimize_to_tray, "关闭到托盘"),
                );
                if available {
                    tray_toggle.on_hover_text("关闭窗口后从托盘图标恢复，也可以重新打开 Pulse。");
                    tray::hide_on_close(self.cfg.minimize_to_tray);
                } else {
                    tray_toggle.on_disabled_hover_text("托盘不可用");
                }
                let mut requested = self.autostart;

                if ui
                    .checkbox(&mut requested, "开机自启")
                    .on_hover_text("当前用户登录 Windows 时打开 Pulse，不自动启用热键或执行任务")
                    .changed()
                {
                    match startup::set(requested) {
                        Ok(actual) => {
                            self.autostart = actual;
                            self.startup_error = None;
                        }

                        Err(e) => self.startup_error = Some(format!("设置开机自启失败：{e}")),
                    }
                }
            });
        });
    }
    fn task_panel(&mut self, ui: &mut Ui, armed: bool, h: f32) {
        ui.horizontal_top(|ui| {
            self.sidebar(ui, armed, h);

            ui.vertical(|ui| {
                ui.set_width(ui.available_width());

                ui.add_enabled_ui(!armed, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(title(ui, "任务名称", 14.));

                        ui.add(
                            egui::TextEdit::singleline(&mut self.cfg.tasks[self.selected].name)
                                .char_limit(30)
                                .desired_width(ui.available_width() - 108.),
                        );

                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui
                                .pop_enabled(
                                    !armed
                                        && self.cfg.tasks.len() > 1
                                        && !self.cfg.referenced(self.selected),
                                    Button::new(Text::new("移除任务").color(RED))
                                        .fill(C::from_rgb(255, 220, 201))
                                        .stroke(egui::Stroke::NONE),
                                )
                                .clicked()
                            {
                                let task = &self.cfg.tasks[self.selected];

                                if let Some((rect, text)) = ui.data(|d| {
                                    d.get_temp::<(egui::Rect, String)>(egui::Id::unique((
                                        "task", task.id,
                                    )))
                                }) {
                                    self.removed = Some((rect, text, Instant::now()))
                                }

                                self.cfg.tasks.remove(self.selected);
                                self.selected = self.selected.saturating_sub(1);
                            }
                        });
                    });

                    egui::ScrollArea::vertical()
                        .id_salt("params")
                        .max_height(h - 34.)
                        .auto_shrink([false, false])
                        .show(ui, |ui| self.parameters(ui));
                });
            });
        });
    }
    fn leave_dialog(&mut self, ui: &mut Ui) {
        if let Some(log) = self.leave {
            let modal = egui::Modal::new(egui::Id::unique("leave")).show(ui.ctx(), |ui| {
                ui.heading("保存宏草稿后切换？");

                ui.horizontal(|ui| {
                    if ui.pop("保存并切换").clicked() {
                        if let Some(editor) = &mut self.editor
                            && editor.apply(&mut self.cfg, self.selected)
                        {
                            self.navigate(log)
                        }

                        self.leave = None;
                    }

                    if ui.pop("放弃并切换").clicked() {
                        self.navigate(log)
                    }

                    if ui.pop("取消").clicked() {
                        self.leave = None
                    }
                });
            });

            if modal.should_close() {
                self.leave = None
            }
        }
    }
    fn navigate(&mut self, log: bool) {
        self.editor = None;
        self.leave = None;
        self.show_log = log;
        self.tab_at = Instant::now();
    }
    fn sound_dialog(&mut self, ctx: &egui::Context) {
        if !self.sounds {
            return;
        }
        use crate::sound::Pack;
        let s = &mut self.cfg.sound;
        let m = egui::Modal::new(egui::Id::unique("sound"))
            .frame(card().inner_margin(16))
            .show(ctx, |ui| {
                ui.set_width(340.);
                ui.horizontal(|ui| {
                    ui.label(title(ui, "音效设置", 17.));
                    switch(ui, &mut s.enabled, "音效总开关");
                });
                ui.separator();
                ui.add_enabled_ui(s.enabled, |ui| {
                    ui.horizontal(|ui| {
                        for (p, name) in [
                            (Pack::Bubble, "软泡泡"),
                            (Pack::Wood, "木鱼"),
                            (Pack::Pixel, "8-bit 像素"),
                        ] {
                            if choice(ui, name, s.pack == p) {
                                s.pack = p
                            }
                        }
                    });
                    for (i, (v, name)) in
                        [(&mut s.ui, "UI 交互音效"), (&mut s.clicks, "连点反馈音效")]
                            .into_iter()
                            .enumerate()
                    {
                        ui.horizontal(|ui| {
                            ui.allocate_ui(egui::vec2(133., 27.), |ui| {
                                ui.set_min_width(133.);
                                switch(ui, v, name);
                            });
                            ui.add_enabled_ui(*v, |ui| {
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().slider_width = 130.;
                                    amber_slider(ui, egui::Slider::new(&mut s.volume[i], 0..=100));
                                    ui.add(
                                        egui::DragValue::new(&mut s.volume[i])
                                            .range(0..=100)
                                            .suffix(" %"),
                                    );
                                });
                            });
                        });
                    }
                    label(ui, "连点反馈最多每秒 10 次，高频点击合并播放。");
                });
                if ui
                    .pop_enabled(
                        true,
                        Button::new("完成").fill(SKY).min_size(egui::vec2(68., 28.)),
                    )
                    .clicked()
                {
                    ui.close()
                }
            });
        if m.should_close() {
            self.sounds = false
        }
    }
    fn log(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            ui.label(title(ui, "运行日志", 17.));
            label(ui, "本次启用 · 最新事件在前");
            if ui.pop("返回设置").clicked() {
                self.navigate(false)
            }
        });
        ui.separator();
        if self.status.logs.is_empty() {
            label(ui, "还没有事件。启用热键后会在这里显示任务状态和异常。")
        }
        egui::ScrollArea::vertical()
            .id_salt("run-log")
            .max_height(ui.available_height() - 10.)
            .show(ui, |ui| {
                for line in self.status.logs.iter().rev() {
                    ui.label(line);
                }
            });
    }
    fn parameters(&mut self, ui: &mut Ui) {
        let origin = ui.next_widget_position();
        let width = ui.available_width() - 5.;
        let w = width * 0.5 - 26.;
        const ROW: f32 = 58.;
        const HEADING: f32 = 34.;
        const GAP: f32 = 9.;
        let mut y = 0.;
        let mut rows = [0.; 6];
        let mut first = 0;
        for (kind, (name, count)) in [("基础设置", 3), ("触发设置", 1), ("快捷键设置", 2)]
            .into_iter()
            .enumerate()
        {
            let height = HEADING + count as f32 * ROW;
            section(
                ui,
                egui::Rect::from_min_size(origin + egui::vec2(0., y), egui::vec2(width, height)),
                kind,
                name,
            );
            for (i, offset) in rows[first..first + count].iter_mut().enumerate() {
                *offset = y + HEADING - 1. + i as f32 * ROW;
            }
            first += count;
            y += height + GAP;
        }
        let task = &mut self.cfg.tasks[self.selected];
        let plan = &mut task.plan;
        let mut col = 0usize;
        let mut field = |name: &str, draw: &mut dyn FnMut(&mut Ui)| {
            let pos = origin + egui::vec2(13. + (col % 2) as f32 * width * 0.5, rows[col / 2]);
            let rect = egui::Rect::from_min_size(pos, egui::vec2(w, ROW));
            ui.scope_builder(
                egui::UiBuilder::new()
                    .id_salt(col)
                    .max_rect(rect)
                    .layout(egui::Layout::top_down(egui::Align::Min)),
                |ui| {
                    ui.spacing_mut().item_spacing = egui::vec2(5., 3.);
                    ui.spacing_mut().button_padding.x = 6.;
                    ui.label(Text::new(name).size(13.).color(MUTED));
                    draw(ui);
                },
            );
            col += 1;
        };
        field("目标窗口", &mut |ui| {
            ui.horizontal(|ui| {
                let name = task
                    .target
                    .as_ref()
                    .map_or_else(|| "触发时的前台窗口".into(), |t| t.label());
                if ui.pop("选择窗口").clicked() {
                    self.filter.clear();
                    self.windows = Some(targets::list());
                }
                if task.target.is_some() && ui.pop("清除").clicked() {
                    task.target = None
                }
                ui.add_sized(
                    [ui.available_width(), 27.],
                    egui::Label::new(Text::new(&name).color(BLUE)).truncate(),
                )
                .on_hover_text(name);
            });
        });
        if let Some(actions) = &task.actions {
            field("宏动作", &mut |ui| {
                ui.horizontal(|ui| {
                    ui.label(Text::new(format!("{} 个顶层动作", actions.len())).color(BLUE));
                });
            });
        } else {
            field("输出按键", &mut |ui| {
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
                    if matches!(plan.button, Key::Keyboard(_) | Key::Side1 | Key::Side2) {
                        keyboard(ui, &mut plan.button, true, true)
                    } else if choice(ui, "键盘/侧键", false) {
                        plan.button = Key::Keyboard(32)
                    }
                });
            });
        }
        field(
            if task.actions.is_some() {
                "轮间等待"
            } else {
                "执行间隔"
            },
            &mut |ui| {
                ui.horizontal(|ui| {
                    timing_slider(ui, &mut plan.interval_ms, 10..=60000);
                });
            },
        );
        field("按下时长", &mut |ui| {
            if task.actions.is_some() {
                label(ui, "由宏动作指定")
            } else if task.game_mode && !matches!(plan.button, Key::Keyboard(_)) {
                label(ui, "40 ms · 分开发送按下和松开")
            } else {
                ui.horizontal(|ui| {
                    timing_slider(ui, &mut plan.hold_ms, 0..=59999);
                });
            }
        });
        field("鼠标模式", &mut |ui| {
            if task.actions.is_some() || matches!(plan.button, Key::Keyboard(_)) {
                label(ui, "仅鼠标连点可用")
            } else {
                ui.horizontal(|ui| {
                    switch(ui, &mut task.game_mode, "游戏兼容模式");
                    if task.game_mode {
                        label(
                            ui,
                            &format!("实际 {} ms", workspace::game_interval(plan.interval_ms)),
                        );
                    }
                });
            }
        });
        field("执行上限", &mut |ui| {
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
                    ui.add(egui::DragValue::new(d).range(1..=86400000).suffix(" ms"));
                }
                if let Some(n) = &mut plan.count {
                    ui.add(egui::DragValue::new(n).range(1..=1000000).suffix(" 次"));
                }
            });
        });
        field("触发方式", &mut |ui| {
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
        });
        field("启动延迟", &mut |ui| {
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
                if ui.pop("默认").clicked() {
                    task.delay_ms = None
                }
            });
        });
        for (name, id, h) in [
            ("启动 / 停止", "toggle", &mut task.toggle),
            ("暂停 / 恢复", "pause", &mut self.cfg.settings.pause),
            ("全局急停", "stop", &mut self.cfg.settings.emergency),
        ] {
            field(name, &mut |ui| {
                let rect = egui::Rect::from_min_size(
                    ui.max_rect().right_top() - egui::vec2(48., 2.),
                    egui::vec2(48., 21.),
                );
                ui.scope_builder(egui::UiBuilder::new().max_rect(rect), |ui| {
                    ui.spacing_mut().interact_size.y = 20.;
                    ui.spacing_mut().button_padding.y = 1.;
                    if ui
                        .pop_enabled(
                            true,
                            Button::new(Text::new("录入").color(BLUE))
                                .fill(TINT)
                                .stroke(egui::Stroke::NONE),
                        )
                        .clicked()
                    {
                        self.recording = Some((id, self.selected));
                        capture::start();
                    }
                });
                binding(ui, id, h);
            });
        }
        let row = self.status.rows.get(self.selected);
        field("执行统计", &mut |ui| {
            if let Some(r) = row {
                let time = if !r.countdown.is_zero() {
                    format!("{:.1} 秒后启动", r.countdown.as_secs_f32())
                } else {
                    r.remaining
                        .map_or(String::new(), |d| format!("剩余 {:.1} 秒", d.as_secs_f32()))
                };
                label(
                    ui,
                    &format!(
                        "{} · {} 次 · 跳过 {}  {}",
                        r.state, r.count, r.skipped, time
                    ),
                )
            } else {
                label(ui, "暂停和急停对所有任务生效")
            }
        });
        ui.advance_cursor_after_rect(egui::Rect::from_min_size(
            origin,
            egui::vec2(width, y - GAP + 2.),
        ));
    }
    fn sidebar(&mut self, ui: &mut Ui, armed: bool, h: f32) {
        let rect = egui::Rect::from_min_size(ui.next_widget_position(), egui::vec2(178., h));
        shell(ui.painter(), rect, 19, 2.);
        Frame::new().inner_margin(11).show(ui, |ui| {
            ui.vertical(|ui| {
                ui.set_width(156.);
                ui.set_min_height(h - 23.);
                ui.horizontal(|ui| {
                    ui.label(title(ui, "任务列表", 15.));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui
                            .pop_enabled(
                                !armed && self.cfg.tasks.len() < 16,
                                Button::new("+  新建").fill(GOLD),
                            )
                            .clicked()
                        {
                            self.cfg.add();
                            self.selected = self.cfg.tasks.len() - 1;
                            self.added = Some((self.cfg.tasks[self.selected].id, Instant::now()));
                        }
                    });
                });
                ui.add_space(2.);
                let list = egui::ScrollArea::vertical()
                    .id_salt("task-list")
                    .max_height(h - 218.)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        for (i, task) in self.cfg.tasks.iter().enumerate() {
                            let row = self.status.rows.get(i);
                            let text = format!(
                                "{}  ·  {}\n{}   {}   {} 次",
                                task.name.chars().take(6).collect::<String>(),
                                hotkey(&task.toggle),
                                if task.actions.is_some() {
                                    "宏".into()
                                } else {
                                    key_name(task.plan.button)
                                },
                                row.map_or("待命", |r| r.state),
                                row.map_or(0, |r| r.count)
                            );
                            let t = self
                                .added
                                .filter(|(id, _)| *id == task.id)
                                .map_or(1., |(_, at)| cubic(progress(ui, at, 200.)));
                            ui.push_id(task.id, |ui| {
                                ui.multiply_opacity(t.max(0.01));
                                let r = ui.pop_sized(
                                    [149., 62.],
                                    Button::new(
                                        Text::new(&text)
                                            .size(13.)
                                            .color(INK)
                                            .line_height(Some(20.)),
                                    )
                                    .wrap()
                                    .stroke(if i == self.selected {
                                        egui::Stroke::new(2., INK)
                                    } else {
                                        egui::Stroke::NONE
                                    })
                                    .fill(if i == self.selected { TINT } else { SOFT }),
                                );
                                let dot = match row.map(|r| r.state) {
                                    Some("运行") => MINT,
                                    Some("暂停" | "失焦保护" | "倒计时") => GOLD,
                                    _ => C::WHITE,
                                };
                                ui.painter().circle(
                                    r.rect.right_top() + egui::vec2(-11., 11.),
                                    4.,
                                    dot,
                                    egui::Stroke::new(1.4, INK),
                                );
                                if t < 1. {
                                    r.scroll_to_me(None)
                                }
                                ui.data_mut(|d| {
                                    d.insert_temp(
                                        egui::Id::unique(("task", task.id)),
                                        (r.rect, text),
                                    )
                                });
                                if r.on_hover_text(&task.name).clicked() {
                                    self.selected = i
                                }
                            });
                        }
                    });
                if let Some((rect, text, at)) = &self.removed {
                    let t = cubic(progress(ui, *at, 200.));
                    if t < 1. {
                        let p = ui.painter().with_clip_rect(list.inner_rect);
                        let start = paint_start(ui);
                        p.rect(
                            *rect,
                            10,
                            SKY.gamma_multiply(1. - t),
                            egui::Stroke::new(2., INK.gamma_multiply(1. - t)),
                            egui::StrokeKind::Inside,
                        );
                        p.text(
                            rect.center(),
                            egui::Align2::CENTER_CENTER,
                            text,
                            egui::FontId::proportional(13.),
                            INK.gamma_multiply(1. - t),
                        );
                        scale_paint(ui, start, rect.center(), 1. - 0.35 * t);
                    } else {
                        self.removed = None
                    }
                }
                ui.horizontal(|ui| {
                    let i = self.selected;
                    let n = self.cfg.tasks.len();
                    if ui
                        .pop_enabled(!armed && n < 16, Button::new("复制"))
                        .clicked()
                    {
                        self.selected = self.cfg.duplicate(i);
                        self.added = Some((self.cfg.tasks[self.selected].id, Instant::now()));
                    }
                    if ui
                        .pop_enabled(!armed && i > 0, Button::new("上移"))
                        .clicked()
                    {
                        self.cfg.tasks.swap(i, i - 1);
                        self.selected -= 1;
                    }
                    if ui
                        .pop_enabled(!armed && i + 1 < n, Button::new("下移"))
                        .clicked()
                    {
                        self.cfg.tasks.swap(i, i + 1);
                        self.selected += 1;
                    }
                });
                ui.separator();
                let task = &self.cfg.tasks[self.selected];
                let row = self.status.rows.get(self.selected);
                let live =
                    row.is_some_and(|r| matches!(r.state, "运行" | "倒计时" | "暂停" | "失焦保护"));
                card()
                    .fill(C::from_rgb(198, 233, 219))
                    .stroke(egui::Stroke::NONE)
                    .inner_margin(11)
                    .show(ui, |ui| {
                        ui.set_width(134.);
                        ui.horizontal(|ui| {
                            label(ui, if live { "近一秒" } else { "末次采样" });
                            let (rect, _) =
                                ui.allocate_exact_size(egui::vec2(24., 22.), egui::Sense::hover());
                            let p = rect.center();
                            ui.painter().circle_filled(p, 3., INK);
                            if let Some(at) = self.pulse {
                                let t = feedback_progress(ui, at, live);
                                if t < 1. {
                                    ui.painter().circle_stroke(
                                        p,
                                        5. + 7. * t,
                                        egui::Stroke::new(2., INK.gamma_multiply(1. - t)),
                                    );
                                }
                            }
                        });
                        let value = row.map_or_else(|| "—".into(), |r| r.cps.to_string());
                        ui.label(title(
                            ui,
                            format!(
                                "{value} {}",
                                if task.actions.is_some() {
                                    "轮/秒"
                                } else {
                                    "CPS"
                                }
                            ),
                            24.,
                        ));
                        label(
                            ui,
                            &if task.actions.is_some() {
                                format!("轮间隔 {} ms", task.plan.interval_ms)
                            } else {
                                format!(
                                    "计划 {:.2} 次 / 秒",
                                    1000. / task.timing().interval_ms as f64
                                )
                            },
                        );
                    });
            });
        });
    }
}

fn fonts(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    let root = std::env::var_os("WINDIR").unwrap_or_else(|| "C:\\Windows".into());
    for file in ["msyh.ttc", "simhei.ttf", "simsun.ttc"] {
        if let Ok(data) = std::fs::read(std::path::Path::new(&root).join("Fonts").join(file)) {
            fonts
                .font_data
                .insert("cn".into(), egui::FontData::from_owned(data).into());
            for family in fonts.families.values_mut() {
                family.push("cn".into())
            }
            break;
        }
    }
    if let Ok(data) = std::fs::read(std::path::Path::new(&root).join("Fonts/msyhbd.ttc")) {
        fonts
            .font_data
            .insert("bold".into(), egui::FontData::from_owned(data).into());
        let mut family = fonts.families[&egui::FontFamily::Proportional].clone();
        family.insert(0, "bold".into());
        fonts
            .families
            .insert(egui::FontFamily::Name("pulse-bold".into()), family);
        ctx.data_mut(|d| d.insert_temp(egui::Id::unique("bold-loaded"), true));
    }
    ctx.set_fonts(fonts);
}

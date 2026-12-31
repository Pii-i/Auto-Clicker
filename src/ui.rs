use crate::worker::{Job, Status};
use eframe::egui::{self, Button, Color32 as C, Frame, RichText as Text, Ui};
use pulse::{domain::Key, scheduler::click::Plan};

const BLUE: C = C::from_rgb(136, 184, 255);
const MUTED: C = C::from_rgb(161, 175, 198);
const DARK: C = C::from_rgb(16, 20, 29);
const PANEL: C = C::from_rgb(27, 34, 47);
const RED: C = C::from_rgb(255, 142, 152);
pub fn open() -> eframe::Result {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([720., 470.])
            .with_min_inner_size([660., 465.]),
        ..Default::default()
    };
    eframe::run_native(
        "Pulse  ·  鼠标连点",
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
            Ok(Box::new(App {
                plan: Plan::default(),
                job: None,
                status: Status {
                    state: "待命",
                    message: "先启用热键，再切换到目标窗口按 F8 开始".into(),
                    count: 0,
                },
            }))
        }),
    )
}
struct App {
    plan: Plan,
    job: Option<Job>,
    status: Status,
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
impl eframe::App for App {
    fn ui(&mut self, ui: &mut Ui, _: &mut eframe::Frame) {
        if let Some(job) = &self.job {
            while let Ok(s) = job.updates.try_recv() {
                self.status = s
            }
            if job.done() {
                for s in job.updates.try_iter() {
                    self.status = s
                }
                self.job = None
            } else {
                ui.ctx()
                    .request_repaint_after(std::time::Duration::from_millis(150));
            }
        }
        let armed = self.job.is_some();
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
                    label(ui, "鼠标连点");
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
                        label(ui, "Ctrl + Alt + F10");
                    });
                });
                ui.add_space(4.);
                card().show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        ui.label(
                            Text::new(self.status.state)
                                .size(19.)
                                .strong()
                                .color(if armed { BLUE } else { C::WHITE }),
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            label(ui, "次点击");
                            ui.label(
                                Text::new(self.status.count.to_string())
                                    .size(23.)
                                    .strong()
                                    .color(BLUE),
                            );
                        });
                    });
                    ui.add(
                        egui::Label::new(Text::new(&self.status.message).size(14.).color(MUTED))
                            .truncate(),
                    )
                    .on_hover_text(&self.status.message);
                });
                ui.add_space(2.);
                card().show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.add_enabled_ui(!armed, |ui| {
                        egui::Grid::new("plan")
                            .min_col_width(92.)
                            .spacing([16., 15.])
                            .show(ui, |ui| {
                                label(ui, "鼠标按键");
                                ui.horizontal(|ui| {
                                    for (k, name) in [
                                        (Key::Left, "左键"),
                                        (Key::Right, "右键"),
                                        (Key::Middle, "中键"),
                                    ] {
                                        if choice(ui, name, self.plan.button == k) {
                                            self.plan.button = k
                                        }
                                    }
                                });
                                ui.end_row();
                                label(ui, "点击间隔");
                                ui.horizontal(|ui| {
                                    ui.add(
                                        egui::DragValue::new(&mut self.plan.interval_ms)
                                            .range(10..=60000)
                                            .suffix(" ms"),
                                    );
                                    label(
                                        ui,
                                        &format!(
                                            "约 {:.2} 次 / 秒",
                                            1000. / self.plan.interval_ms as f64
                                        ),
                                    );
                                });
                                ui.end_row();
                                label(ui, "执行次数");
                                ui.horizontal(|ui| {
                                    if choice(ui, "定次", self.plan.count.is_some()) {
                                        self.plan.count.get_or_insert(10);
                                    }
                                    if choice(ui, "无限", self.plan.count.is_none()) {
                                        self.plan.count = None
                                    }
                                    if let Some(n) = &mut self.plan.count {
                                        ui.add(
                                            egui::DragValue::new(n)
                                                .range(1..=1000000)
                                                .suffix(" 次"),
                                        );
                                    }
                                });
                                ui.end_row();
                            });
                    });
                });
                ui.add_space(3.);
                if ui
                    .add_enabled_ui(!armed, |ui| {
                        ui.add_sized(
                            [ui.available_width(), 44.],
                            Button::new(
                                Text::new(if armed {
                                    "热键已启用"
                                } else {
                                    "启用热键"
                                })
                                .size(16.)
                                .strong()
                                .color(DARK),
                            )
                            .fill(BLUE)
                            .corner_radius(9),
                        )
                    })
                    .inner
                    .clicked()
                {
                    self.job = Some(Job::arm(self.plan, ui.ctx().clone()));
                }
                ui.horizontal_wrapped(|ui| {
                    label(ui, "F8   开始 / 停止");
                    ui.separator();
                    label(ui, "Ctrl + Alt + F9   暂停 / 恢复");
                    ui.separator();
                    label(ui, "移出目标或失焦自动暂停");
                });
            });
    }
}

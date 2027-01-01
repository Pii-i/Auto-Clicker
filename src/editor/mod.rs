//! 宏草稿与已应用的任务配置分离。所有测试预览都只使用 MockInput。
mod properties;
use crate::ui::style::{GOLD, INK, MINT, PAPER, Pop, SKY, TINT, shell, title};
use crate::{
    sequence::{Cursor, Program, Progress, Step},
    workspace::{Workspace, key_name},
};
use eframe::egui::{self, Button, Color32 as C, RichText as Text, Ui};
use properties::{describe, edit, templates};
use pulse::{
    domain::{Action, Op},
    input::{Event, MockInput},
};
use std::{sync::Arc, time::Duration};

const BLUE: C = C::from_rgb(32, 87, 98);

const SUB: C = C::from_rgb(65, 91, 99);
#[derive(Clone, PartialEq)]
struct Draft {
    actions: Vec<Action>,
    path: Vec<usize>,
    selected: usize,
}
fn level<'a>(actions: &'a mut Vec<Action>, path: &[usize]) -> &'a mut Vec<Action> {
    if let Some((&i, tail)) = path.split_first() {
        if let Op::Loop {
            actions: children, ..
        } = &mut actions[i].op
        {
            return level(children, tail);
        }
        unreachable!("路径仅由进入循环组产生")
    }
    actions
}
fn number(actions: &mut [Action], next: &mut u64) {
    for action in actions {
        *next += 1;
        action.id = *next;
        if let Op::Loop { actions, .. } = &mut action.op {
            number(actions, next)
        }
    }
}
pub struct Editor {
    initial: Vec<Action>,
    trial: Option<crate::worker::Job>,
    trial_dialog: bool,
    draft: Draft,
    undo: Vec<Draft>,
    redo: Vec<Draft>,
    notice: String,
    preview: Vec<String>,
    error: bool,
    confirm: bool,
}
pub enum Exit {
    Apply,
    Discard,
    Simple,
}
impl Editor {
    pub fn new(cfg: &Workspace, i: usize) -> Self {
        let task = &cfg.tasks[i];
        let actions = task.actions.clone().unwrap_or_else(|| {
            vec![Action {
                id: 1,
                op: Op::Tap {
                    key: task.plan.button,
                    hold_ms: u64::from(task.timing().hold_ms.max(1)),
                },
            }]
        });
        Self {
            initial: actions.clone(),
            trial: None,
            trial_dialog: false,
            draft: Draft {
                actions,
                path: vec![],
                selected: 0,
            },
            undo: vec![],
            redo: vec![],
            preview: vec![],
            error: false,
            confirm: false,
            notice: "草稿未应用。模拟测试不会向系统发送输入。".into(),
        }
    }
    fn changed(&mut self, old: Draft) {
        if old.actions == self.draft.actions {
            return;
        }
        let mut nodes = 0;
        number(&mut self.draft.actions, &mut nodes);
        if nodes > 10000 {
            self.draft = old;
            self.fail("动作数超过 10000".into());
            return;
        }
        self.undo.push(old);
        if self.undo.len() > 40 {
            self.undo.remove(0);
        }
        self.redo.clear();
        self.reset();
    }
    fn reset(&mut self) {
        self.error = false;
        self.notice = "草稿有更改，应用后生效。".into();
        self.preview.clear();
    }
    fn fail(&mut self, msg: String) {
        self.error = true;
        self.notice = msg;
        self.preview.clear();
    }
    fn history(&mut self, back: bool) {
        let (from, to) = if back {
            (&mut self.undo, &mut self.redo)
        } else {
            (&mut self.redo, &mut self.undo)
        };
        if let Some(snapshot) = from.pop() {
            to.push(std::mem::replace(&mut self.draft, snapshot));
            self.reset()
        }
    }
    fn test_config(
        &mut self,
        cfg: &Workspace,
        index: usize,
        single: bool,
    ) -> Result<Workspace, String> {
        let mut temp = cfg.clone();
        let actions = if single {
            let d = &mut self.draft;
            let a = level(&mut d.actions, &d.path)
                .get(d.selected)
                .ok_or("先选择动作")?
                .clone();
            // 单独预览边沿时补齐配对，防止产生悬空的模拟按键。
            match a.op {
                Op::Down(k) => vec![
                    a,
                    Action {
                        id: 0,
                        op: Op::Up(k),
                    },
                ],
                Op::Up(k) => vec![
                    Action {
                        id: 0,
                        op: Op::Down(k),
                    },
                    a,
                ],
                _ => vec![a],
            }
        } else {
            self.draft.actions.clone()
        };
        temp.tasks[index].actions = Some(actions);
        temp.tasks[index].plan.count = Some(1);
        temp.tasks[index].plan.duration_ms = None;
        temp.tasks[index].plan.hold_ms = 0;
        Ok(temp)
    }
    fn test(&mut self, cfg: &Workspace, index: usize, single: bool) -> Result<(), String> {
        let temp = self.test_config(cfg, index, single)?;
        let program = Program::compile(&temp, temp.tasks[index].id)?;
        let (trace, events, time) = simulate(program)?;
        self.preview = trace;
        self.error = false;
        self.notice = format!(
            "{}模拟完成   ·   {} 个输入事件   ·   {} ms   ·   未发送真实输入",
            if single { "单步" } else { "单轮" },
            events,
            time.as_millis()
        );
        Ok(())
    }
    pub fn trial(&self) -> Option<&crate::worker::Job> {
        self.trial.as_ref()
    }
    pub fn modified(&self) -> bool {
        self.initial != self.draft.actions
    }
    pub fn apply(&mut self, cfg: &mut Workspace, index: usize) -> bool {
        let mut candidate = cfg.clone();
        candidate.tasks[index].actions = Some(self.draft.actions.clone());
        match candidate.validate() {
            Ok(()) => {
                *cfg = candidate;
                true
            }
            Err(e) => {
                self.fail(e);
                false
            }
        }
    }
    pub fn show(&mut self, ui: &mut Ui, cfg: &mut Workspace, index: usize) -> Option<Exit> {
        if let Some(job) = &self.trial {
            let done = job.done();
            ui.heading("实机试运行");
            ui.label(format!(
                "切换到目标窗口，按 {} 触发一次。急停：{}",
                crate::workspace::hotkey(&cfg.tasks[index].toggle),
                crate::workspace::hotkey(&cfg.settings.emergency)
            ));
            if let Ok(status) = job.latest.lock() {
                ui.label(&status.message);
                if let Some(row) = status.rows.get(index) {
                    ui.label(row.state);
                }
                if done {
                    self.notice = status.message.clone();
                }
            }
            if ui
                .pop(Text::new("全部停止并返回编辑器").color(C::from_rgb(165, 42, 70)))
                .clicked()
            {
                job.stop()
            }
            if done {
                self.trial = None;
            }
            ui.ctx().request_repaint_after(Duration::from_millis(80));
            return None;
        }
        let mut result = None;
        ui.horizontal(|ui| {
            ui.label(title(ui, "宏编辑器", 17.));
            ui.add_sized(
                [120., 27.],
                egui::Label::new(Text::new(&cfg.tasks[index].name).color(BLUE)).truncate(),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .pop_enabled(
                        true,
                        Button::new(Text::new("  应用宏  ").color(C::BLACK)).fill(MINT),
                    )
                    .clicked()
                    && self.apply(cfg, index)
                {
                    result = Some(Exit::Apply)
                }
                if ui.pop("放弃草稿").clicked() {
                    result = Some(Exit::Discard)
                }
                if cfg.tasks[index].actions.is_some() && ui.pop("恢复普通连点").clicked() {
                    self.confirm = true
                }
                if ui
                    .pop_enabled(!self.redo.is_empty(), Button::new("重做"))
                    .clicked()
                {
                    self.history(false)
                }
                if ui
                    .pop_enabled(!self.undo.is_empty(), Button::new("撤销"))
                    .clicked()
                {
                    self.history(true)
                }
            });
        });
        let old = self.draft.clone();
        let d = &mut self.draft;
        ui.horizontal(|ui| {
            if !d.path.is_empty() && ui.pop("返回上一级").clicked() {
                d.selected = d.path.pop().unwrap_or(0);
            }
            ui.label(
                Text::new(if d.path.is_empty() {
                    "主序列".into()
                } else {
                    format!("循环组  ·  第 {} 层", d.path.len())
                })
                .color(BLUE),
            );
            ui.label(Text::new("拖动序号排序，点击动作编辑参数").color(SUB));
        });
        let list = level(&mut d.actions, &d.path);
        let width = ui.available_width();
        let height = (ui.available_height() - 114.).max(290.);
        ui.horizontal_top(|ui| {
            panel(ui, 128., height, |ui| {
                ui.label(title(ui, "添加动作", 15.));
                ui.separator();
                egui::ScrollArea::vertical()
                    .id_salt("library")
                    .max_height(height - 48.)
                    .show(ui, |ui| {
                        for (s, op) in templates(cfg, index) {
                            if ui
                                .pop_sized(
                                    [118., 28.],
                                    Button::new(s).fill(TINT).stroke(egui::Stroke::NONE),
                                )
                                .clicked()
                            {
                                list.push(Action { id: 0, op });
                                d.selected = list.len() - 1;
                            }
                        }
                    });
            });
            panel(ui, width - 462., height, |ui| {
                ui.horizontal(|ui| {
                    ui.label(title(ui, format!("动作序列  ·  {}", list.len()), 14.));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let i = d.selected;
                        if ui
                            .pop_enabled(i < list.len(), Button::new("删除"))
                            .clicked()
                        {
                            list.remove(i);
                            d.selected = i.min(list.len().saturating_sub(1));
                        }
                        if ui
                            .pop_enabled(i < list.len(), Button::new("复制"))
                            .clicked()
                        {
                            list.insert(i + 1, list[i].clone());
                            d.selected = i + 1;
                        }
                        if ui
                            .pop_enabled(i + 1 < list.len(), Button::new("下移"))
                            .clicked()
                        {
                            list.swap(i, i + 1);
                            d.selected = i + 1;
                        }
                        if ui
                            .pop_enabled(i > 0 && i < list.len(), Button::new("上移"))
                            .clicked()
                        {
                            list.swap(i, i - 1);
                            d.selected = i - 1;
                        }
                    });
                });
                ui.separator();
                let mut reorder = None;
                egui::ScrollArea::vertical()
                    .id_salt(("list", &d.path))
                    .max_height(height - 52.)
                    .show(ui, |ui| {
                        if list.is_empty() {
                            ui.label("从左侧添加动作");
                        }
                        for (i, a) in list.iter().enumerate() {
                            let row = ui
                                .horizontal(|ui| {
                                    let grip = ui
                                        .add(
                                            egui::Label::new(
                                                Text::new(format!("{:02}", i + 1)).color(BLUE),
                                            )
                                            .sense(egui::Sense::drag()),
                                        )
                                        .on_hover_cursor(egui::CursorIcon::Grab);
                                    grip.dnd_set_drag_payload(i);
                                    let title = describe(&a.op, cfg);
                                    if ui
                                        .pop_sized(
                                            [ui.available_width(), 34.],
                                            Button::new(Text::new(&title).color(INK))
                                                .truncate()
                                                .fill(if i == d.selected { SKY } else { PAPER }),
                                        )
                                        .on_hover_text(&title)
                                        .clicked()
                                    {
                                        d.selected = i;
                                    }
                                })
                                .response;
                            if row.dnd_hover_payload::<usize>().is_some() {
                                ui.painter().hline(
                                    row.rect.x_range(),
                                    row.rect.bottom(),
                                    egui::Stroke::new(2., BLUE),
                                );
                            }
                            if let Some(from) = row.dnd_release_payload::<usize>() {
                                reorder = Some((*from, i))
                            }
                        }
                    });
                if let Some((from, to)) = reorder
                    && from < list.len()
                {
                    let a = list.remove(from);
                    list.insert(to, a);
                    d.selected = to;
                }
            });
            panel(ui, 260., height, |ui| {
                ui.label(title(ui, "动作属性", 15.));
                ui.separator();
                if let Some(a) = list.get_mut(d.selected) {
                    ui.label(Text::new(describe(&a.op, cfg)).color(BLUE));
                    if ui.push_id(a.id, |ui| edit(ui, &mut a.op, cfg, index)).inner {
                        d.path.push(d.selected);
                        d.selected = 0
                    }
                }
                ui.separator();
                ui.label(Text::new("模拟时间线").color(SUB));
                egui::ScrollArea::vertical()
                    .id_salt("trace")
                    .max_height((height - 238.).max(72.))
                    .show(ui, |ui| {
                        if self.preview.is_empty() {
                            ui.label("选择单步测试或预览一轮。");
                        }
                        for line in &self.preview {
                            ui.label(line);
                        }
                    });
            });
        });
        self.changed(old);
        ui.add_space(3.);
        let face = egui::Rect::from_min_size(
            ui.next_widget_position(),
            egui::vec2(ui.available_width(), 50.),
        );
        shell(ui.painter(), face, 25, 3.);
        ui.scope_builder(
            egui::UiBuilder::new()
                .max_rect(face.shrink2(egui::vec2(11., 6.)))
                .layout(egui::Layout::left_to_right(egui::Align::Center)),
            |ui| {
                if ui.pop("单步测试").clicked()
                    && let Err(e) = self.test(cfg, index, true)
                {
                    self.fail(e)
                }
                if ui.pop("预览一轮").clicked()
                    && let Err(e) = self.test(cfg, index, false)
                {
                    self.fail(e)
                }
                if ui
                    .pop_enabled(true, Button::new("实机试运行…").fill(GOLD))
                    .clicked()
                {
                    self.trial_dialog = true
                }
                ui.add(
                    egui::Label::new(Text::new(&self.notice).color(if self.error {
                        C::from_rgb(165, 42, 70)
                    } else {
                        SUB
                    }))
                    .truncate(),
                )
                .on_hover_text(&self.notice);
            },
        );
        ui.advance_cursor_after_rect(face);
        if self.trial_dialog {
            let m=egui::Modal::new(egui::Id::unique("trial")).show(ui.ctx(),|ui|{
                let t=&cfg.tasks[index];
                ui.set_width(460.);
                ui.heading("确认真实键鼠输入");
                ui.label(format!("目标：{}",t.target.as_ref().map_or_else(||"触发时的前台窗口".into(),|b|b.label())));
                ui.label(format!("只启用当前任务和全局控制键。60 秒内切到目标按 {} 开始，急停 {}。",crate::workspace::hotkey(&t.toggle),crate::workspace::hotkey(&cfg.settings.emergency)));
                ui.label("试运行使用当前草稿，仅执行一次，不保存更改。单独测试按下或释放时会补齐另一半按键事件。");
                ui.horizontal(|ui|{
                    for (single,title) in [(true,"启用选中动作"),(false,"启用完整一轮")]{
                        if ui.pop(title).clicked(){
                            match self.test_config(cfg,index,single).and_then(|test|{test.validate()?;Ok(test)}){
                                Ok(test)=>{self.trial=Some(crate::worker::Job::trial(test,ui.ctx().clone(),index));self.error=false;}
                                Err(e)=>self.fail(e),
                            }
                            self.trial_dialog=false;
                        }
                    }
                    if ui.pop("取消").clicked(){self.trial_dialog=false}
                });
            });
            if m.should_close() {
                self.trial_dialog = false
            }
        }
        if self.confirm {
            let m = egui::Modal::new(egui::Id::unique("remove_macro")).show(ui.ctx(), |ui| {
                ui.label("恢复普通连点会移除此任务的宏序列。");
                ui.horizontal(|ui| {
                    if ui.pop("移除宏").clicked() {
                        let mut candidate = cfg.clone();
                        candidate.tasks[index].actions = None;
                        match candidate.validate() {
                            Ok(()) => {
                                *cfg = candidate;
                                result = Some(Exit::Simple)
                            }
                            Err(e) => self.fail(e),
                        }
                        self.confirm = false
                    }
                    if ui.pop("取消").clicked() {
                        self.confirm = false
                    }
                });
            });
            if m.should_close() {
                self.confirm = false
            }
        }
        result
    }
}
fn panel(ui: &mut Ui, width: f32, height: f32, draw: impl FnOnce(&mut Ui)) {
    egui::Frame::new()
        .fill(PAPER)
        .corner_radius(19)
        .stroke(egui::Stroke::new(2., INK))
        .inner_margin(8)
        .show(ui, |ui| {
            ui.vertical(|ui| {
                ui.set_width(width);
                ui.set_min_height(height);
                draw(ui)
            })
        });
}
fn simulate(program: Program) -> Result<(Vec<String>, usize, Duration), String> {
    let mut c = Cursor::new(Arc::new(program));
    let mut mock = MockInput::default();
    let mut now = Duration::ZERO;
    let mut lines = vec![];
    loop {
        if lines.len() < 200
            && let Some(step) = c.program.steps.get(c.index)
        {
            let text = match step {
                Step::Wait(n) => format!("等待 {n} ms"),
                Step::Input(Event::Down(k)) => format!("按下 {}", key_name(*k)),
                Step::Input(Event::Up(k)) => format!("松开 {}", key_name(*k)),
                Step::Input(Event::Scroll(n)) => format!("滚轮 {n:+}"),
                Step::Input(Event::Move(_, x, y)) => format!("移动至 {x}, {y}"),
                Step::Stop => "停止".into(),
            };
            lines.push(format!("{} ms    {text}", now.as_millis()));
        }
        if c.advance(now, &mut mock).map_err(|e| e.to_string())? != Progress::More {
            break;
        }
        now = c.due;
    }
    if c.program.steps.len() > 200 {
        lines.push("仅显示前 200 步".into())
    }
    Ok((lines, mock.events.len(), now))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn edit_history_and_isolated_test() {
        let w = Workspace::default();
        let mut editor = Editor::new(&w, 0);
        let before = editor.draft.clone();
        editor.draft.actions.push(Action {
            id: 0,
            op: Op::Wait(200),
        });
        editor.draft.selected = 1;
        editor.changed(before);
        editor.history(true);
        assert_eq!(editor.draft.actions.len(), 1);
        editor.history(false);
        assert_eq!(editor.draft.actions[1].id, 2);
        editor.test(&w, 0, true).unwrap();
        assert!(editor.notice.contains("200 ms"));
        let trial = editor.test_config(&w, 0, false).unwrap();
        assert_eq!(trial.tasks[0].plan.count, Some(1));
        assert!(w.tasks[0].actions.is_none());
        assert_eq!(w.tasks[0].plan.count, Some(10));
    }
}

#[cfg(test)]
mod acceptance;

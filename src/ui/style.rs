use super::*;
use egui::{FontId, Id, Response, Stroke, vec2};

pub(crate) const INK: C = C::from_rgb(28, 52, 70);
pub(crate) const SKY: C = C::from_rgb(135, 210, 207);
pub(crate) const PAPER: C = C::from_rgb(255, 250, 233);
pub const MINT: C = C::from_rgb(102, 193, 164);
pub const PINK: C = C::from_rgb(240, 102, 77);
pub const TINT: C = C::from_rgb(211, 237, 229);
pub const GOLD: C = C::from_rgb(250, 193, 83);
pub const LINE: C = C::from_rgb(202, 208, 193);
pub const TRACK: C = C::from_rgb(228, 228, 213);
pub const SOFT: C = C::from_rgb(242, 239, 219);
pub const FEEDBACK_FRAME: Duration = Duration::from_millis(100);
pub fn title(ui: &Ui, s: impl Into<String>, size: f32) -> Text {
    let family = egui::FontFamily::Name("pulse-bold".into());
    let text = Text::new(s).size(size).strong().color(INK);
    if ui.ctx().data(|d| {
        d.get_temp::<bool>(Id::unique("bold-loaded"))
            .unwrap_or(false)
    }) {
        text.family(family)
    } else {
        text
    }
}
pub fn theme(ctx: &egui::Context) {
    ctx.set_theme(egui::Theme::Light);
    let mut v = egui::Visuals::light();
    v.window_shadow = Default::default();
    v.popup_shadow = Default::default();
    v.window_fill = PAPER;
    v.panel_fill = BACKGROUND;
    v.window_stroke = Stroke::new(2., INK);
    v.selection.bg_fill = SKY;
    v.selection.stroke = Stroke::new(1.8, INK);
    v.slider_trailing_fill = true;
    v.window_corner_radius = 15.into();
    let w = &mut v.widgets;
    for (s, c, n) in [
        (&mut w.inactive, C::from_rgb(255, 253, 243), 1.6),
        (&mut w.hovered, TINT, 2.),
        (&mut w.active, SKY, 2.),
        (&mut w.open, SKY, 2.),
        (&mut w.noninteractive, PAPER, 1.),
    ] {
        s.bg_fill = c;
        s.weak_bg_fill = c;
        s.fg_stroke = Stroke::new(1.7, INK);
        s.bg_stroke = Stroke::new(n, INK);
        s.corner_radius = 14.into();
        s.expansion = 0.;
    }
    w.noninteractive.bg_stroke = Stroke::new(1., LINE);
    ctx.set_visuals(v);
    ctx.global_style_mut(|s| {
        s.animation_time = 0.16;
        s.spacing.button_padding = vec2(7., 4.);
        s.spacing.interact_size = vec2(34., 27.);
        s.spacing.item_spacing = vec2(6., 5.);
    });
}
pub fn cubic(t: f32) -> f32 {
    1. - (1. - t).powi(3)
}
fn back(t: f32, k: f32) -> f32 {
    let u = t - 1.;
    1. + (k + 1.) * u.powi(3) + k * u * u
}
pub fn progress(ui: &Ui, at: Instant, ms: f32) -> f32 {
    let t = at.elapsed().as_secs_f32() * 1000.;
    if t >= ms {
        return 1.;
    }
    // Native presentation is vsynced. A second timer can miss the next refresh.
    ui.ctx().request_repaint();
    t / ms
}

#[derive(Clone, Copy)]
struct Motion {
    target: bool,
    from: f32,
    started: f64,
}

#[derive(Clone, Copy)]
enum Curve {
    Button,
    Switch,
    Highlight,
}

impl Motion {
    fn sample(self, now: f64, curve: Curve) -> (f32, f32) {
        let duration = match (curve, self.target) {
            (Curve::Button, true) => 0.100,
            (Curve::Button, false) => 0.200,
            _ => 0.180,
        };
        let t = ((now - self.started) / duration).clamp(0., 1.) as f32;
        let eased = match curve {
            Curve::Button if self.target => back(t, 0.5).min(1.),
            // Spread the rebound over several refreshes instead of peaking at frame two.
            Curve::Button => back(t.powf(1.5), 4.),
            Curve::Switch => back(t, 1.7),
            Curve::Highlight => cubic(t),
        };
        let end = if self.target { 1. } else { 0. };
        (self.from + (end - self.from) * eased, t)
    }

    fn retarget(&mut self, now: f64, target: bool, curve: Curve) {
        if target != self.target {
            self.from = self.sample(now, curve).0;
            self.started = now;
            self.target = target;
        }
    }
}

fn transition(ui: &Ui, id: Id, on: bool, curve: Curve) -> (f32, f32) {
    // All widgets in a pass sample the same clock. Reverse from the in-flight value.
    let now = ui.input(|i| i.time);
    let motion = ui.data_mut(|d| {
        let previous = d.get_temp::<Motion>(id);
        if let Some(motion) = previous
            && motion.target == on
        {
            return motion;
        }
        let mut motion = previous.unwrap_or(Motion {
            target: on,
            from: if on { 1. } else { 0. },
            started: now - 1.,
        });
        motion.retarget(now, on, curve);
        d.insert_temp(id, motion);
        motion
    });
    let (value, t) = motion.sample(now, curve);
    if t < 1. {
        ui.ctx().request_repaint();
    }
    (value, t)
}

pub fn paint_start(ui: &Ui) -> egui::layers::ShapeIdx {
    let layer = ui.layer_id();
    ui.ctx().graphics_mut(|g| g.entry(layer).next_idx())
}

pub fn scale_paint(ui: &Ui, start: egui::layers::ShapeIdx, center: egui::Pos2, scale: f32) {
    let layer = ui.layer_id();
    let trans = egui::emath::TSTransform::new(center.to_vec2() * (1. - scale), scale);
    ui.ctx().graphics_mut(|g| {
        let list = g.entry(layer);
        for i in start.0..list.next_idx().0 {
            list.mutate_shape(egui::layers::ShapeIdx(i), |s| {
                s.transform_after_tessellation = trans * s.transform_after_tessellation;
            });
        }
    });
}

// Keep hit testing and text layout stable. Transform the finished geometry so even
// a fraction of a pixel of motion survives egui's normal pixel snapping.
pub fn tab_content(ui: &mut Ui, t: f32, draw: impl FnOnce(&mut Ui)) {
    if t >= 1. {
        draw(ui);
        return;
    }
    let layer = ui.layer_id();
    let start = ui.ctx().graphics_mut(|g| g.entry(layer).next_idx());
    ui.multiply_opacity(cubic(t).max(0.01));
    draw(ui);
    let slide = 1. - t * t * (3. - 2. * t);
    let transform = egui::emath::TSTransform::from_translation(vec2(0., 8. * slide));
    ui.ctx().graphics_mut(|g| {
        let list = g.entry(layer);
        list.transform_after_rounding_range(start, list.next_idx(), transform);
    });
}

pub fn signal(ui: &Ui) {
    ui.data_mut(|d| d.insert_temp(Id::unique("ui-cue"), true));
}
pub fn take_signal(ui: &Ui) -> bool {
    ui.data_mut(|d| {
        d.remove_temp::<bool>(Id::unique("ui-cue"))
            .unwrap_or_default()
    })
}
pub(crate) trait Pop {
    fn pop(&mut self, text: impl Into<egui::WidgetText>) -> Response;
    fn pop_enabled(&mut self, enabled: bool, b: Button<'_>) -> Response;
    fn pop_sized(&mut self, size: [f32; 2], b: Button<'_>) -> Response;
}
impl Pop for Ui {
    fn pop(&mut self, text: impl Into<egui::WidgetText>) -> Response {
        self.pop_enabled(true, Button::new(text))
    }
    fn pop_sized(&mut self, size: [f32; 2], b: Button<'_>) -> Response {
        self.pop_enabled(true, b.min_size(size.into()))
    }
    fn pop_enabled(&mut self, enabled: bool, b: Button<'_>) -> Response {
        let start = paint_start(self);
        let r = self.add_enabled(enabled, b);
        let down = r.is_pointer_button_down_on();
        let (press, _) = transition(self, r.id.with("press"), down, Curve::Button);
        if r.hovered() && !down && r.enabled() {
            self.painter()
                .rect_stroke(r.rect, 14, Stroke::new(2., INK), egui::StrokeKind::Inside);
        }
        let scale = 1. - 0.08 * press;
        if (scale - 1.).abs() > 0.0001 {
            scale_paint(self, start, r.rect.center(), scale);
        }
        if r.clicked() {
            signal(self)
        }
        r
    }
}
pub fn switch(ui: &mut Ui, on: &mut bool, text: &str) -> bool {
    let font = FontId::proportional(13.);
    let galley = ui.painter().layout_no_wrap(text.into(), font, INK);
    let (rect, r) = ui.allocate_exact_size(vec2(40. + galley.size().x, 27.), egui::Sense::click());
    if r.clicked() {
        *on = !*on;
        signal(ui)
    }
    let (t, _) = transition(ui, r.id.with("switch"), *on, Curve::Switch);
    let c = rect.left_center() + vec2(17., 0.);
    ui.painter().rect(
        egui::Rect::from_center_size(c, vec2(34., 19.)),
        10,
        if *on { GOLD } else { TRACK },
        Stroke::new(if r.hovered() { 2.6 } else { 1.8 }, INK),
        egui::StrokeKind::Inside,
    );
    ui.painter().circle(
        c + vec2(14. * (t - 0.5), 0.),
        6.5,
        PAPER,
        Stroke::new(1.6, INK),
    );
    ui.painter().galley(
        rect.left_center() + vec2(40., -galley.size().y / 2.),
        galley,
        INK,
    );
    r.clicked()
}
// The solid lower rim belongs to the face, without a blurred drop shadow.
pub fn shell(p: &egui::Painter, r: egui::Rect, radius: u8, depth: f32) {
    p.rect_filled(r.translate(vec2(0., depth)), radius, INK);
    p.rect(
        r,
        radius,
        PAPER,
        Stroke::new(2.4, INK),
        egui::StrokeKind::Inside,
    );
}

pub fn run_button(ui: &mut Ui, armed: bool, running: bool, enabled: bool) -> bool {
    let (f, t) = transition(ui, Id::unique("running"), running, Curve::Highlight);
    let active = enabled || armed;
    let (rect, r) = ui.allocate_exact_size(
        vec2(149., 42.),
        if active {
            egui::Sense::click()
        } else {
            egui::Sense::hover()
        },
    );
    let r = if active {
        r.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        r
    };
    let (press, _) = transition(
        ui,
        r.id.with("press"),
        active && r.is_pointer_button_down_on(),
        Curve::Button,
    );
    let start = paint_start(ui);
    let p = ui.painter();
    let c = rect.left_center() + vec2(22., 0.);
    let base = if !active {
        TRACK
    } else if r.hovered() {
        C::from_rgb(255, 136, 102)
    } else {
        PINK
    };
    let fill = C::from(egui::Rgba::from(base) * (1. - f) + egui::Rgba::from(GOLD) * f);
    p.circle(
        c,
        19.,
        fill,
        Stroke::new(if r.hovered() && active { 2.8 } else { 2.2 }, INK),
    );
    if armed {
        p.rect_filled(egui::Rect::from_center_size(c, vec2(13., 13.)), 3, INK);
    } else {
        p.add(egui::Shape::convex_polygon(
            vec![c + vec2(-4.5, -8.), c + vec2(8.5, 0.), c + vec2(-4.5, 8.)],
            INK,
            Stroke::NONE,
        ));
    }
    let text = if running {
        "运行中 · 停止"
    } else if armed {
        "已启用 · 停止"
    } else {
        "启用全部热键"
    };
    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, active, text));
    let galley =
        egui::WidgetText::from(title(ui, text, 14.).color(if active { INK } else { MUTED }))
            .into_galley(
                ui,
                Some(egui::TextWrapMode::Extend),
                100.,
                egui::TextStyle::Button,
            );
    p.galley(
        rect.left_center() + vec2(51., -galley.size().y * 0.5),
        galley,
        INK,
    );
    if running {
        let tick = ui.input(|i| (i.time / 0.1) as i32);
        let beat = (tick % 6 - 3).abs() as f32 / 3.;
        p.circle_filled(rect.right_center() - vec2(5., 0.), 3. + beat, MINT);
        if t < 1. {
            p.circle_stroke(c, 19. + 6. * t, Stroke::new(2., INK.gamma_multiply(1. - t)));
        }
    }
    if press.abs() > 0.001 {
        scale_paint(ui, start, rect.center(), 1. - 0.08 * press);
    }
    if active && r.clicked() {
        signal(ui);
        true
    } else {
        false
    }
}

pub fn gauge(p: &egui::Painter, c: egui::Pos2) {
    let pen = Stroke::new(2., INK);
    let arc = |a: f32, r: f32| c + vec2(a.cos(), a.sin()) * r;
    let mut path: Vec<_> = (0..=24)
        .map(|n| arc(2.56 + n as f32 * 4.3 / 24., 10.))
        .collect();
    path.push(path[0]);
    p.line(path, pen);
    for i in 0..5 {
        let a = std::f32::consts::PI + i as f32 * std::f32::consts::FRAC_PI_4;
        p.line_segment([arc(a, 6.), arc(a, 7.)], Stroke::new(1.4, INK));
    }
    p.line_segment([c + vec2(0., 2.), c + vec2(4., -3.)], pen);
    p.circle_filled(c + vec2(0., 2.), 1.8, INK);
}

// A read-only indicator of the selected task, driven solely by the existing snapshots.
pub fn meter(ui: &mut Ui, plan: &pulse::scheduler::click::Plan, row: Option<&crate::worker::Row>) {
    let count = row.map_or(0, |r| r.count);
    let (fraction, caption, tip) = if let Some(limit) = plan.count {
        (
            Some(count as f32 / limit.max(1) as f32),
            format!("{count} / {limit}"),
            "所选任务 · 已执行 / 总次数",
        )
    } else if let Some(ms) = plan.duration_ms {
        let done = row.is_some_and(|r| r.state == "完成");
        let ratio = if done {
            1.
        } else {
            row.and_then(|r| r.remaining).map_or(0., |left| {
                1. - left.as_secs_f32() * 1000. / ms.max(1) as f32
            })
        };
        (
            Some(ratio),
            format!("{:.0}%", 100. * ratio.clamp(0., 1.)),
            "所选任务 · 定时进度",
        )
    } else {
        (None, format!("{count} 次"), "所选任务 · 无上限")
    };
    let (r, response) =
        ui.allocate_exact_size(vec2(ui.available_width(), 32.), egui::Sense::hover());
    let p = ui.painter();
    gauge(p, r.left_center() + vec2(12., 1.));
    let galley = egui::WidgetText::from(title(ui, caption, 14.)).into_galley(
        ui,
        Some(egui::TextWrapMode::Extend),
        140.,
        egui::TextStyle::Button,
    );
    let pos = r.right_center() - vec2(galley.size().x + 5., galley.size().y / 2.);
    let left = r.left() + 44.;
    let right = (pos.x - 19.).max(left + 12.);
    let rail = egui::Rect::from_center_size(
        egui::pos2((left + right) * 0.5, r.center().y),
        vec2(right - left, 8.),
    );
    p.rect_filled(rail, 5, TRACK);
    if let Some(value) = fraction {
        let x = egui::lerp(left..=right, value.clamp(0., 1.));
        p.rect_filled(
            egui::Rect::from_min_max(rail.min, egui::pos2(x, rail.bottom())),
            5,
            GOLD,
        );
        p.rect_stroke(rail, 5, Stroke::new(1.7, INK), egui::StrokeKind::Middle);
        p.circle(
            egui::pos2(x, rail.center().y),
            8.5,
            GOLD,
            Stroke::new(2., INK),
        );
    } else {
        p.rect_stroke(rail, 5, Stroke::new(1.7, INK), egui::StrokeKind::Middle);
        p.circle_filled(rail.center(), 13., PAPER);
        p.text(
            rail.center(),
            egui::Align2::CENTER_CENTER,
            "∞",
            FontId::proportional(21.),
            INK,
        );
    }
    p.galley(pos, galley, INK);
    response.on_hover_text(tip);
}

// Preserve native keyboard, pointer, logarithmic mapping and focus handling.
// The rail and thumb use different colors, which egui normally couples.
pub fn amber_slider(ui: &mut Ui, slider: egui::Slider<'_>) {
    let start = paint_start(ui);
    let response = ui
        .scope(|ui| {
            ui.spacing_mut().slider_rail_height = 6.;
            ui.visuals_mut().selection.bg_fill = GOLD;
            let w = &mut ui.visuals_mut().widgets;
            w.inactive.corner_radius = 3.into();
            w.inactive.bg_fill = TRACK;
            w.inactive.fg_stroke = Stroke::new(2.3, INK);
            w.hovered.fg_stroke = Stroke::new(2.7, INK);
            w.active.fg_stroke = Stroke::new(2.7, INK);
            ui.add(
                slider
                    .show_value(false)
                    .handle_shape(egui::style::HandleShape::Circle),
            )
        })
        .inner;
    let layer = ui.layer_id();
    let tint = if response.hovered() {
        C::from_rgb(255, 211, 112)
    } else {
        GOLD
    };
    let opacity = ui.painter().opacity();
    ui.ctx().graphics_mut(|g| {
        let list = g.entry(layer);
        let mut first = true;
        for i in start.0..list.next_idx().0 {
            list.mutate_shape(egui::layers::ShapeIdx(i), |s| match &mut s.shape {
                egui::Shape::Rect(rail) if first => {
                    rail.stroke = Stroke::new(1.8, INK.gamma_multiply(opacity));
                    rail.stroke_kind = egui::StrokeKind::Outside;
                    first = false;
                }
                egui::Shape::Circle(thumb) => {
                    thumb.fill = tint.gamma_multiply(opacity);
                    thumb.radius = 9.3;
                }
                _ => {}
            });
        }
    });
}
pub fn timing_slider(ui: &mut Ui, value: &mut u32, range: std::ops::RangeInclusive<u32>) {
    ui.spacing_mut().slider_width = ui.available_width() - 89.;
    amber_slider(
        ui,
        egui::Slider::new(value, range.clone())
            .logarithmic(true)
            .smallest_positive(1.),
    );
    ui.add(egui::DragValue::new(value).range(range).suffix(" ms"))
        .on_hover_text("可直接输入毫秒数。按下时长为 0 时即时松开。");
}

// The click ring samples elapsed time in 100 ms steps even during a fast UI transition.
pub fn feedback_progress(ui: &Ui, at: Instant, live: bool) -> f32 {
    let elapsed = at.elapsed();
    if elapsed >= FEEDBACK_FRAME * 2 {
        return 1.;
    }
    let step = if elapsed < FEEDBACK_FRAME { 1 } else { 2 };
    // Live status snapshots already wake the UI at 10 Hz.
    if !live {
        ui.ctx()
            .request_repaint_after(FEEDBACK_FRAME * step - elapsed);
    }
    (step - 1) as f32 * 0.5
}

pub fn brand(ui: &mut Ui) {
    let (r, _) = ui.allocate_exact_size(vec2(29., 29.), egui::Sense::hover());
    let p = ui.painter();
    p.rect(r, 15, GOLD, Stroke::new(2., INK), egui::StrokeKind::Inside);
    p.line(
        [
            (-10., 0.),
            (-6., 0.),
            (-3., -7.),
            (1., 7.),
            (5., -3.),
            (7., 0.),
            (10., 0.),
        ]
        .into_iter()
        .map(|(x, y)| r.center() + vec2(x, y))
        .collect(),
        Stroke::new(2.2, INK),
    );
    ui.label(title(ui, "Pulse", 20.));
}

// Section headers share a single outline, leaving the parameter cells open.
pub fn section(ui: &Ui, rect: egui::Rect, kind: usize, name: &str) {
    let p = ui.painter();
    shell(p, rect, 19, 2.);
    let c = rect.left_top() + vec2(22., 16.);
    let pen = Stroke::new(1.7, INK);
    match kind {
        0 => {
            for (y, x) in [(-4., -3.), (4., 3.)] {
                p.line_segment([c + vec2(-8., y), c + vec2(8., y)], pen);
                p.circle(c + vec2(x, y), 2.8, GOLD, pen);
            }
        }
        1 => {
            let points: Vec<_> = [
                (2., -8.),
                (-6., 1.),
                (-1., 1.),
                (-3., 8.),
                (6., -2.),
                (1., -2.),
                (2., -8.),
            ]
            .into_iter()
            .map(|(x, y)| c + vec2(x, y))
            .collect();
            p.line(points, Stroke::new(2., INK));
        }
        _ => {
            p.rect(
                egui::Rect::from_center_size(c, vec2(19., 13.)),
                3,
                TINT,
                pen,
                egui::StrokeKind::Inside,
            );
            for x in [-5., 0., 5.] {
                p.circle_filled(c + vec2(x, -2.), 1., INK);
            }
            p.line_segment([c + vec2(-4., 2.), c + vec2(4., 2.)], pen);
        }
    }
    let font = if ui.data(|d| {
        d.get_temp::<bool>(Id::unique("bold-loaded"))
            .unwrap_or(false)
    }) {
        FontId::new(15., egui::FontFamily::Name("pulse-bold".into()))
    } else {
        FontId::proportional(15.)
    };
    p.text(
        c + vec2(16., 0.),
        egui::Align2::LEFT_CENTER,
        name,
        font,
        INK,
    );
    p.hline(
        rect.left() + 110. ..=rect.right() - 15.,
        c.y,
        Stroke::new(1., LINE),
    );
    p.vline(
        rect.center().x,
        rect.top() + 34. ..=rect.bottom() - 11.,
        Stroke::new(1., LINE),
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reversing_mid_gesture_preserves_position() {
        for curve in [Curve::Button, Curve::Switch, Curve::Highlight] {
            let mut m = Motion {
                started: 0.,
                target: true,
                from: 0.,
            };
            for (time, target) in [(0.017, false), (0.043, true), (0.095, false)] {
                let before = m.sample(time, curve).0;
                m.retarget(time, target, curve);
                assert_eq!(before, m.sample(time, curve).0);
            }
            assert_eq!(m.sample(1., curve), (0., 1.));
        }
    }

    #[test]
    fn button_rebounds_once_and_settles() {
        let mut motion = Motion {
            started: 0.,
            target: true,
            from: 0.,
        };
        let scale = |m: Motion, t| 1. - 0.08 * m.sample(t, Curve::Button).0;
        assert_eq!(scale(motion, 0.1), 0.92);
        motion.retarget(0.1, false, Curve::Button);
        let max = (0..=24)
            .map(|i| scale(motion, 0.1 + i as f64 / 120.))
            .fold(0., f32::max);
        assert!((1.028..1.032).contains(&max));
        assert_eq!(scale(motion, 0.31), 1.);
    }
}

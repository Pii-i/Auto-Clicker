use super::*;
use pulse::domain::{Key, Modifier, Position};
const A: Key = Key::Keyboard(65);
const B: Key = Key::Keyboard(66);
fn tap(key: Key) -> Op {
    Op::Tap { key, hold_ms: 30 }
}
fn list(ops: Vec<Op>) -> Vec<Action> {
    let mut actions: Vec<_> = ops.into_iter().map(|op| Action { id: 0, op }).collect();
    number(&mut actions, &mut 0);
    actions
}
fn repeat(count: u32, ops: Vec<Op>) -> Op {
    Op::Loop {
        count,
        actions: list(ops),
    }
}
fn preview(ops: Vec<Op>) -> Result<(Vec<String>, usize, Duration), String> {
    let mut w = Workspace::default();
    w.tasks[0].actions = Some(list(ops));
    simulate(Program::compile(&w, 1)?)
}
#[test]
fn b03_task_limit() {
    let mut w = Workspace::default();
    for _ in 0..16 {
        w.add();
    }
    assert_eq!(w.tasks.len(), 16);
    w.duplicate(0);
    assert_eq!(w.tasks.len(), 16);
    w.tasks.pop();
    w.duplicate(0);
    assert_eq!(w.tasks.len(), 16);
    w.validate().unwrap();
}
#[test]
fn b04_names() {
    let mut w = Workspace::default();
    for (name, ok) in [
        (" ".into(), false),
        ("字".repeat(30), true),
        ("字".repeat(31), false),
    ] {
        w.tasks[0].name = name;
        assert_eq!(w.validate().is_ok(), ok);
    }
}
#[test]
fn b07_b08_reserved_bindings() {
    let w = Workspace::default();
    let mut t = w.clone();
    t.add();
    t.tasks[1].toggle = t.tasks[0].toggle.clone();
    assert!(t.validate().is_err());
    let mut t = w.clone();
    t.tasks[0].toggle = t.settings.pause.clone();
    assert!(t.validate().is_err());
    let mut t = w.clone();
    t.tasks[0].plan.button = Key::Keyboard(120);
    assert!(t.validate().is_err());
    let mut t = w.clone();
    t.tasks[0].toggle.key = Key::Keyboard(115);
    t.tasks[0].toggle.modifiers = vec![Modifier::Alt];
    assert!(t.validate().is_err());
    let mut t = w.clone();
    t.tasks[0].while_held = true;
    t.tasks[0].toggle.modifiers = vec![Modifier::Ctrl];
    assert!(t.validate().is_err());
    t.tasks[0].while_held = false;
    t.tasks[0].toggle.key = Key::Side1;
    assert!(t.validate().is_err());
    t.tasks[0].toggle.modifiers.clear();
    t.validate().unwrap();
    t.settings.emergency.key = Key::Side2;
    t.settings.emergency.modifiers.clear();
    assert!(t.validate().is_err());
}
#[test]
fn c03_c04_c05_c10_limits() {
    let mut w = Workspace::default();
    for (n, ok) in [(9, false), (10, true), (60000, true), (60001, false)] {
        w.tasks[0].plan.interval_ms = n;
        assert_eq!(w.validate().is_ok(), ok);
    }
    w.tasks[0].plan.interval_ms = 200;
    for (n, ok) in [(0, true), (199, true), (200, false), (201, false)] {
        w.tasks[0].plan.hold_ms = n;
        assert_eq!(w.validate().is_ok(), ok);
    }
    w.tasks[0].plan.hold_ms = 0;
    for (n, ok) in [(0, false), (1, true), (1000000, true), (1000001, false)] {
        w.tasks[0].plan.count = Some(n);
        assert_eq!(w.validate().is_ok(), ok);
    }
    w.tasks[0].plan.count = None;
    for (n, ok) in [(0, false), (1, true), (86400000, true), (86400001, false)] {
        w.tasks[0].plan.duration_ms = Some(n);
        assert_eq!(w.validate().is_ok(), ok);
    }
    w.tasks[0].plan.duration_ms = None;
    for (n, ok) in [(0, true), (3600000, true), (3600001, false)] {
        w.tasks[0].delay_ms = Some(n);
        assert_eq!(w.validate().is_ok(), ok);
    }
}
#[test]
fn e01_e03_draft_and_preview() {
    let mut w = Workspace::default();
    w.tasks[0].plan.button = A;
    let mut e = Editor::new(&w, 0);
    assert_eq!(e.draft.actions, list(vec![Op::Tap { key: A, hold_ms: 1 }]));
    e.draft.actions = list(vec![
        tap(A),
        Op::Wait(200),
        Op::Tap {
            key: Key::Left,
            hold_ms: 20,
        },
    ]);
    e.test(&w, 0, true).unwrap();
    assert!(e.notice.contains("2 个输入事件") && e.notice.contains("30 ms"));
    e.test(&w, 0, false).unwrap();
    assert!(e.notice.contains("4 个输入事件") && e.notice.contains("250 ms"));
    assert!(w.tasks[0].actions.is_none());
    assert_eq!(w.tasks[0].plan.hold_ms, 0);
}
#[test]
fn e04_e12_paired_keys() {
    let (_, n, t) = preview(vec![Op::Down(A), Op::Wait(100), Op::Up(A)]).unwrap();
    assert_eq!((n, t.as_millis()), (2, 100));
    for op in [Op::Down(A), Op::Up(A)] {
        let w = Workspace::default();
        let mut e = Editor::new(&w, 0);
        e.draft.actions = list(vec![op]);
        assert!(e.test(&w, 0, false).is_err());
        e.test(&w, 0, true).unwrap();
        assert!(e.notice.contains("2 个输入事件"));
    }
}
#[test]
fn e05_e06_mouse_and_chord() {
    for (op, count, ms) in [
        (
            Op::Hold {
                key: Key::Left,
                hold_ms: 500,
            },
            2,
            500,
        ),
        (
            Op::DoubleClick {
                button: Key::Left,
                gap_ms: 80,
            },
            4,
            80,
        ),
        (
            Op::Chord {
                keys: vec![Key::Keyboard(17), Key::Keyboard(67)],
                hold_ms: 40,
            },
            4,
            40,
        ),
        (Op::Scroll(1), 1, 0),
        (Op::Scroll(-1), 1, 0),
        (
            Op::Move {
                position: Position::Relative,
                x: 10,
                y: 0,
            },
            1,
            0,
        ),
        (
            Op::Move {
                position: Position::Absolute,
                x: 100,
                y: 100,
            },
            1,
            0,
        ),
    ] {
        let (_, n, t) = preview(vec![op]).unwrap();
        assert_eq!((n, t.as_millis()), (count, ms));
    }
}
#[test]
fn e07_e08_loops() {
    let l = repeat(3, vec![tap(A), Op::Wait(70)]);
    let (_, n, t) = preview(vec![l.clone()]).unwrap();
    assert_eq!((n, t.as_millis()), (6, 300));
    let (_, n, t) = preview(vec![l, tap(B)]).unwrap();
    assert_eq!((n, t.as_millis()), (8, 330));
    let (lines, n, t) = preview(vec![repeat(100, vec![tap(A)])]).unwrap();
    assert_eq!((lines.len(), n, t.as_millis()), (201, 200, 3000));
    assert!(lines[200].contains("200"));
    assert!(preview(vec![repeat(10000, vec![repeat(10, vec![tap(A)])])]).is_err());
}
#[test]
fn e09_e10_rejections() {
    let mut deep = tap(A);
    for _ in 0..9 {
        deep = repeat(1, vec![deep]);
    }
    for op in [
        deep,
        repeat(25, vec![Op::Wait(3600000)]),
        tap(Key::Keyboard(119)),
        Op::Chord {
            keys: vec![Key::Keyboard(18), Key::Keyboard(9)],
            hold_ms: 40,
        },
        Op::Chord {
            keys: vec![Key::Keyboard(18), Key::Keyboard(115)],
            hold_ms: 40,
        },
    ] {
        assert!(preview(vec![op.clone()]).is_err(), "{op:?}");
    }
    assert!(preview(vec![repeat(1, vec![Op::Down(A)]), Op::Up(A)]).is_err());
}

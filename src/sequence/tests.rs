use super::*;
use pulse::{domain::Position, input::MockInput};
fn list(ops: Vec<Op>) -> Vec<Action> {
    ops.into_iter()
        .enumerate()
        .map(|(n, op)| Action {
            id: n as u64 + 1,
            op,
        })
        .collect()
}
fn cfg(ops: Vec<Op>) -> Workspace {
    let mut w = Workspace::default();
    w.tasks[0].actions = Some(list(ops));
    w
}
fn cursor(w: &Workspace) -> Cursor {
    Cursor::new(Arc::new(Program::compile(w, 1).unwrap()))
}
fn ms(n: u64) -> Duration {
    Duration::from_millis(n)
}
fn play(w: &Workspace) -> (MockInput, Duration, Progress) {
    let mut c = cursor(w);
    let mut b = MockInput::default();
    let mut now = Duration::ZERO;
    for _ in 0..100 {
        let result = c.advance(now, &mut b).unwrap();
        if result != Progress::More {
            return (b, now, result);
        }
        now = c.due;
    }
    panic!("未在预期步数内结束")
}
#[test]
fn chord_and_interrupt() {
    let ctrl = Key::Keyboard(17);
    let k = Key::Keyboard(67);
    let w = cfg(vec![Op::Chord {
        keys: vec![ctrl, k],
        hold_ms: 40,
    }]);
    let (b, time, result) = play(&w);
    assert_eq!(time, ms(40));
    assert_eq!(result, Progress::Round);
    assert_eq!(
        b.events,
        [
            (ms(0), Event::Down(ctrl)),
            (ms(0), Event::Down(k)),
            (ms(40), Event::Up(k)),
            (ms(40), Event::Up(ctrl))
        ]
    );
    let mut c = cursor(&w);
    let mut out = MockInput::default();
    for _ in 0..3 {
        c.advance(ms(0), &mut out).unwrap();
    }
    c.clear(ms(3), &mut out).unwrap();
    c.clear(ms(4), &mut out).unwrap();
    assert_eq!(out.events.len(), 4);
    assert_eq!(out.events[2], (ms(3), Event::Up(k)));
    assert!(c.held.is_empty());
}
#[test]
fn failed_second_press_cleans_first_only() {
    let w = cfg(vec![Op::Chord {
        keys: vec![Key::Left, Key::Right],
        hold_ms: 10,
    }]);
    let mut c = cursor(&w);
    let mut out = MockInput::default();
    out.fail_after(1);
    c.advance(ms(0), &mut out).unwrap();
    assert!(c.advance(ms(0), &mut out).is_err());
    c.clear(ms(1), &mut out).unwrap();
    assert_eq!(
        out.events,
        [
            (ms(0), Event::Down(Key::Left)),
            (ms(1), Event::Up(Key::Left))
        ]
    );
}
#[test]
fn loop_call_reorder_and_stop() {
    let mut w = cfg(vec![
        Op::Loop {
            count: 2,
            actions: vec![Action {
                id: 3,
                op: Op::Call(2),
            }],
        },
        Op::Wait(20),
    ]);
    w.add();
    w.tasks[1].actions = Some(list(vec![Op::Wait(50), Op::Scroll(1)]));
    assert!(w.referenced(1));
    w.tasks.swap(0, 1);
    w.validate().unwrap();
    let (b, time, _) = play(&w);
    assert_eq!(
        b.events,
        [(ms(50), Event::Scroll(1)), (ms(100), Event::Scroll(1))]
    );
    assert_eq!(time, ms(120));
    w.tasks[0].actions = Some(list(vec![Op::Stop]));
    let (b, _, end) = play(&w);
    assert!(b.events.is_empty());
    assert_eq!(end, Progress::Stop);
}
#[test]
fn reject_cycles_unbalanced_and_oversize() {
    let mut w = cfg(vec![Op::Call(2)]);
    assert!(w.validate().is_err());
    w.add();
    w.tasks[1].actions = Some(list(vec![Op::Call(1)]));
    assert!(w.validate().is_err());
    assert!(cfg(vec![Op::Down(Key::Right)]).validate().is_err());
    assert!(cfg(vec![Op::Wait(u64::MAX)]).validate().is_err());
    assert!(
        cfg(vec![Op::Loop {
            count: u32::MAX,
            actions: vec![Action {
                id: 2,
                op: Op::Wait(1)
            }]
        }])
        .validate()
        .is_err()
    );
    assert!(
        cfg(vec![Op::Tap {
            key: Key::Keyboard(119),
            hold_ms: 1
        }])
        .validate()
        .is_err()
    );
}
#[test]
fn move_and_double_click() {
    let w = cfg(vec![
        Op::Move {
            position: Position::Relative,
            x: -10,
            y: 2,
        },
        Op::DoubleClick {
            button: Key::Left,
            gap_ms: 120,
        },
    ]);
    let (b, _, _) = play(&w);
    assert_eq!(b.events.len(), 5);
    assert_eq!(b.events[0].1, Event::Move(Position::Relative, -10, 2));
    assert_eq!(b.events[4], (ms(120), Event::Up(Key::Left)));
}
#[test]
fn legacy_workspace_and_persistence() {
    let dir = std::env::temp_dir().join(format!("pulse-macro-{}", std::process::id()));
    std::fs::create_dir(&dir).unwrap();
    let path = dir.join("state.json");
    let mut old = serde_json::to_value(Workspace::default()).unwrap();
    old["tasks"][0].as_object_mut().unwrap().remove("id");
    std::fs::write(&path, serde_json::to_vec(&old).unwrap()).unwrap();
    let mut data = crate::workspace::load(&path).unwrap();
    assert_eq!(data.tasks[0].id, 1);
    data.tasks[0].actions = Some(list(vec![Op::Wait(80)]));
    crate::workspace::save(&path, &data).unwrap();
    assert_eq!(crate::workspace::load(&path).unwrap(), data);
    std::fs::remove_file(path.with_extension("bak")).unwrap();
    std::fs::remove_file(path).unwrap();
    std::fs::remove_dir(dir).unwrap();
}

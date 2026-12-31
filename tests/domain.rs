use pulse::domain::*;
fn sample() -> ConfigFile {
    ConfigFile::parse(include_bytes!("../examples/basic.json")).unwrap()
}
fn task(c: &mut ConfigFile) -> &mut Task {
    &mut c.profiles[0].tasks[0]
}
fn rejects(c: &ConfigFile, s: &str) {
    let msg = c.validate().unwrap_err().to_string();
    assert!(msg.contains(s), "{msg}");
}
#[test]
fn roundtrip() {
    let c = sample();
    assert_eq!(c.settings, Settings::default());
    assert_eq!(
        ConfigFile::parse(&serde_json::to_vec(&c).unwrap()).unwrap(),
        c
    );
}
#[test]
fn file_limits() {
    assert!(ConfigFile::parse(&vec![0; MAX_BYTES + 1]).is_err());
    assert!(ConfigFile::parse(b"{").is_err());
    let mut c = sample();
    c.schema_version = 2;
    rejects(&c, "schema_version");
}
#[test]
fn interval_and_overflow() {
    let mut c = sample();
    task(&mut c).schedule.interval_ms = 0;
    rejects(&c, "profiles[0].tasks[0].schedule.interval_ms");
    task(&mut c).schedule.interval_ms = u64::MAX;
    rejects(&c, "溢出");
}
#[test]
fn cps_rounding() {
    let mut c = sample();
    let s = &mut task(&mut c).schedule;
    for bad in [0., -1., f64::NAN, 101., f64::INFINITY] {
        assert_eq!(s.set_cps(bad), None)
    }
    assert_eq!(s.cps(), Some(10.));
    assert_eq!(s.set_cps(100.), Some(100.));
    assert_eq!(s.set_cps(3.), Some(1000. / 333.));
}
#[test]
fn binding_order_and_reserved() {
    let mut c = sample();
    let mut h = c.settings.pause.clone();
    h.modifiers.reverse();
    task(&mut c).hotkey = Some(h);
    rejects(&c, "快捷键冲突");
    task(&mut c).hotkey = Some(Hotkey {
        key: Key::Keyboard(123),
        modifiers: vec![],
    });
    rejects(&c, "保留键");
}
#[test]
fn invalid_or_self_triggering_output() {
    for vk in [0, 119, 120, 121, 255] {
        let mut c = sample();
        task(&mut c).actions[0].op = Op::Tap {
            key: Key::Keyboard(vk),
            hold_ms: 1,
        };
        rejects(&c, "actions[0]");
    }
}
#[test]
fn duplicate_ids() {
    let mut c = sample();
    let t = task(&mut c).clone();
    c.profiles[0].tasks.push(t);
    rejects(&c, "任务 ID");
    let mut c = sample();
    let a = task(&mut c).actions[0].clone();
    task(&mut c).actions.push(a);
    rejects(&c, "动作 ID");
}
#[test]
fn calls() {
    let mut c = sample();
    task(&mut c).actions[0].op = Op::Call(2);
    rejects(&c, "不存在");
    let mut b = task(&mut c).clone();
    b.id = 2;
    b.hotkey = None;
    b.actions[0].op = Op::Call(1);
    c.profiles[0].tasks.push(b);
    rejects(&c, "循环引用");
    c.profiles[0].tasks[1].actions[0].op = Op::Wait(1);
    c.validate().unwrap();
}
#[test]
fn budget_and_depth() {
    let mut c = sample();
    let t = task(&mut c);
    for id in 2..=9 {
        let actions = std::mem::take(&mut t.actions);
        t.actions.push(Action {
            id,
            op: Op::Loop { count: 1, actions },
        });
    }
    c.validate().unwrap();
    let t = task(&mut c);
    let actions = std::mem::take(&mut t.actions);
    t.actions.push(Action {
        id: 10,
        op: Op::Loop { count: 1, actions },
    });
    rejects(&c, "8 层");
    task(&mut c).actions[0].op = Op::Loop {
        count: u32::MAX,
        actions: vec![Action {
            id: 1,
            op: Op::Wait(1),
        }],
    };
    rejects(&c, "100000");
}
#[test]
fn key_balance() {
    let mut c = sample();
    task(&mut c).actions[0].op = Op::Up(Key::Right);
    rejects(&c, "未持有");
    task(&mut c).actions[0].op = Op::Down(Key::Right);
    rejects(&c, "未释放");
    task(&mut c).actions.push(Action {
        id: 2,
        op: Op::Up(Key::Right),
    });
    c.validate().unwrap();
}
#[test]
fn trigger_and_queue() {
    let mut c = sample();
    task(&mut c).trigger = Trigger::Once;
    rejects(&c, "limit");
    task(&mut c).schedule.limit = Limit::Count(1);
    task(&mut c).schedule.overlap = Overlap::Queue(17);
    rejects(&c, "overlap");
}

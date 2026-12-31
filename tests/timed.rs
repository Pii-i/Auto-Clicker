use pulse::{
    domain::Key,
    input::{Event, MockInput},
    scheduler::click::{Clicks, Plan},
};
use std::time::Duration;
fn ms(t: u64) -> Duration {
    Duration::from_millis(t)
}
#[test]
fn delayed_start_pauses_before_first_press() {
    let mut b = MockInput::default();
    let mut c = Clicks::new(timed(), ms(300)).unwrap();
    c.pause(ms(100), &mut b).unwrap();
    assert_eq!(c.startup_left(ms(500)), ms(200));
    c.resume(ms(500));
    c.tick(ms(699), &mut b).unwrap();
    assert!(b.events.is_empty());
    c.tick(ms(700), &mut b).unwrap();
    assert_eq!(b.events.len(), 1);
    assert_eq!(c.time_left(ms(700)), Some(ms(120)));
}
fn timed() -> Plan {
    Plan {
        button: Key::Side1,
        count: None,
        hold_ms: 40,
        interval_ms: 100,
        duration_ms: Some(120),
    }
}
#[test]
fn duration_interrupts_hold_and_respects_start() {
    let mut b = MockInput::default();
    let mut c = Clicks::new(timed(), ms(300)).unwrap();
    for t in [299, 300, 320, 340, 399, 400, 419, 420, 500] {
        c.tick(ms(t), &mut b).unwrap()
    }
    assert!(c.finished());
    assert_eq!(c.count(), 1);
    assert_eq!(
        b.events,
        [
            (ms(300), Event::Down(Key::Side1)),
            (ms(340), Event::Up(Key::Side1)),
            (ms(400), Event::Down(Key::Side1)),
            (ms(420), Event::Up(Key::Side1))
        ]
    );
}
#[test]
fn pause_releases_once_and_freezes_time() {
    let mut b = MockInput::default();
    let mut c = Clicks::new(timed(), ms(0)).unwrap();
    c.tick(ms(0), &mut b).unwrap();
    c.pause(ms(10), &mut b).unwrap();
    c.pause(ms(50), &mut b).unwrap();
    c.tick(ms(1000), &mut b).unwrap();
    assert_eq!(b.events.len(), 2);
    assert_eq!(c.time_left(ms(1000)), Some(ms(110)));
    c.resume(ms(1000));
    assert_eq!(c.remaining(ms(1000)), ms(90));
    c.tick(ms(1090), &mut b).unwrap();
    assert!(c.held());
    c.tick(ms(1110), &mut b).unwrap();
    assert!(c.finished());
    assert!(!c.held());
}
#[test]
fn cancel_and_retry_release() {
    let mut b = MockInput::default();
    let mut c = Clicks::new(timed(), ms(0)).unwrap();
    c.tick(ms(0), &mut b).unwrap();
    b.fail_after(0);
    assert!(c.release(ms(4), &mut b).is_err());
    assert!(c.held());
    c.release(ms(5), &mut b).unwrap();
    c.release(ms(6), &mut b).unwrap();
    assert_eq!(b.events.len(), 2);
    assert_eq!(b.events[1], (ms(5), Event::Up(Key::Side1)));
}
#[test]
fn count_only_after_release() {
    let mut b = MockInput::default();
    let mut c = Clicks::new(
        Plan {
            hold_ms: 30,
            count: Some(1),
            button: Key::Side2,
            ..Plan::default()
        },
        ms(0),
    )
    .unwrap();
    c.tick(ms(0), &mut b).unwrap();
    assert_eq!(c.count(), 0);
    assert!(!c.finished());
    c.tick(ms(30), &mut b).unwrap();
    assert_eq!(c.count(), 1);
    assert!(c.finished());
}
#[test]
fn invalid_timing() {
    for p in [
        Plan {
            duration_ms: Some(0),
            ..timed()
        },
        Plan {
            count: Some(1),
            ..timed()
        },
        Plan {
            hold_ms: 100,
            ..timed()
        },
    ] {
        assert!(Clicks::new(p, ms(0)).is_none())
    }
}

use pulse::{
    domain::Key,
    input::{Event, InputBackend, MockInput},
    scheduler::clock::{Clock, ManualClock},
};
use std::time::Duration;
#[test]
fn partial_failure_and_cleanup() {
    let mut time = ManualClock::default();
    let mut input = MockInput::default();
    input.fail_after(1);
    let down = Event::Down(Key::Left);
    let up = Event::Up(Key::Left);
    let err = input
        .send(time.now(), &[down.clone(), Event::Down(Key::Right)])
        .unwrap_err();
    assert_eq!(err.sent, 1);
    let dt = Duration::from_millis(20);
    time.advance(dt).unwrap();
    input.send(time.now(), std::slice::from_ref(&up)).unwrap();
    assert_eq!(input.events, [(Duration::ZERO, down), (dt, up)]);
}
#[test]
fn monotonic_on_overflow() {
    let mut clock = ManualClock::default();
    clock.advance(Duration::MAX).unwrap();
    assert_eq!(clock.advance(Duration::from_nanos(1)), None);
    assert_eq!(clock.now(), Duration::MAX);
}

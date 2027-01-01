use pulse::{
    domain::Key,
    input::{Event, MockInput},
    scheduler::click::{Clicks, Plan},
};
use std::time::Duration;
fn ms(n: u64) -> Duration {
    Duration::from_millis(n)
}
#[test]
fn fixed_count_and_skipped_ticks() {
    let mut input = MockInput::default();
    let mut run = Clicks::new(
        Plan {
            count: Some(3),
            ..Plan::default()
        },
        ms(200),
    )
    .unwrap();
    for n in [0, 199, 200, 201, 300, 400, 500] {
        run.tick(ms(n), &mut input).unwrap()
    }
    assert_eq!(run.count(), 3);
    assert_eq!(
        input
            .events
            .iter()
            .map(|e| e.0.as_millis())
            .collect::<Vec<_>>(),
        [200, 200, 300, 300, 400, 400]
    );
}
#[test]
fn late_wake_does_not_burst() {
    let mut input = MockInput::default();
    let mut run = Clicks::new(Plan::default(), ms(0)).unwrap();
    run.tick(ms(500), &mut input).unwrap();
    run.tick(ms(501), &mut input).unwrap();
    assert_eq!(run.count(), 1);
}
#[test]
fn partial_batch_releases_only_sent_down() {
    for n in [0, 1] {
        let mut input = MockInput::default();
        input.fail_after(n);
        let mut run = Clicks::new(Plan::default(), ms(0)).unwrap();
        assert!(run.tick(ms(0), &mut input).is_err());
        assert!(run.finished());
        run.tick(ms(500), &mut input).unwrap();
        assert_eq!(input.events.len(), 2 * n);
        if n == 1 {
            assert_eq!(input.events[1].1, Event::Up(Key::Left))
        }
    }
}
#[test]
fn keyboard_pairs() {
    for v in [32, 48, 65, 96, 112, 122] {
        let key = Key::Keyboard(v);
        let mut input = MockInput::default();
        let mut run = Clicks::new(
            Plan {
                button: key,
                count: Some(1),
                ..Plan::default()
            },
            ms(0),
        )
        .unwrap();
        run.tick(ms(0), &mut input).unwrap();
        assert_eq!(
            input.events,
            [(ms(0), Event::Down(key)), (ms(0), Event::Up(key))]
        );
        assert!(run.finished());
    }
}
#[test]
fn limits() {
    for plan in [
        Plan {
            button: Key::Keyboard(0),
            ..Plan::default()
        },
        Plan {
            interval_ms: 9,
            ..Plan::default()
        },
        Plan {
            count: Some(0),
            ..Plan::default()
        },
    ] {
        assert!(Clicks::new(plan, ms(0)).is_none());
    }
}

#[test]
fn delayed_game_edges_preserve_gap_but_pause_releases_now() {
    let mut input = MockInput::default();
    let mut run = Clicks::new(
        Plan {
            hold_ms: 40,
            interval_ms: 80,
            ..Plan::default()
        },
        ms(0),
    )
    .unwrap();
    run.tick(ms(0), &mut input).unwrap();
    run.keep_state_until(ms(60));
    run.tick(ms(40), &mut input).unwrap();
    assert!(run.held());
    run.tick(ms(75), &mut input).unwrap();
    run.keep_state_until(ms(100));
    run.tick(ms(80), &mut input).unwrap();
    assert!(!run.held());
    run.tick(ms(100), &mut input).unwrap();
    run.keep_state_until(ms(150));
    run.pause(ms(101), &mut input).unwrap();
    assert!(!run.held());
    assert_eq!(
        input
            .events
            .iter()
            .map(|e| e.0.as_millis())
            .collect::<Vec<_>>(),
        [0, 75, 100, 101]
    );
}

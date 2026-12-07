use std::cell::Cell;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use super::*;

/// A clock the test advances by hand.
struct Clock(Cell<Instant>);

impl Clock {
    fn new() -> Self {
        Self(Cell::new(Instant::now()))
    }

    fn now(&self) -> Instant {
        self.0.get()
    }

    fn advance(&self, by: Duration) {
        self.0.set(self.0.get() + by);
    }
}

fn fail(_: &str) -> Result<u32, String> {
    Err("offline".to_string())
}

fn unreachable_load(_: &str) -> Result<u32, String> {
    panic!("the loader must not run")
}

#[test]
fn failure_within_the_interval_is_not_retried() {
    let cache = ModelCache::new();
    let clock = Clock::new();
    let first = cache.get_or_load("m", || clock.now(), fail).unwrap_err();
    assert_eq!(
        first,
        LoadError {
            message: "offline".into(),
            fresh: true
        }
    );

    clock.advance(RETRY_INTERVAL - Duration::from_secs(1));
    let again = cache
        .get_or_load("m", || clock.now(), unreachable_load)
        .unwrap_err();
    assert_eq!(
        again,
        LoadError {
            message: "offline".into(),
            fresh: false
        }
    );
}

#[test]
fn failure_is_retried_after_the_interval() {
    let cache = ModelCache::new();
    let clock = Clock::new();
    let calls = Cell::new(0);
    let counting_fail = |_: &str| -> Result<u32, String> {
        calls.set(calls.get() + 1);
        Err("still offline".to_string())
    };
    assert!(cache
        .get_or_load("m", || clock.now(), counting_fail)
        .is_err());

    clock.advance(RETRY_INTERVAL);
    let retried = cache
        .get_or_load("m", || clock.now(), counting_fail)
        .unwrap_err();
    assert!(retried.fresh);
    assert_eq!(calls.get(), 2);

    // The second failure restarts the interval.
    clock.advance(RETRY_INTERVAL - Duration::from_secs(1));
    let remembered = cache
        .get_or_load("m", || clock.now(), unreachable_load)
        .unwrap_err();
    assert!(!remembered.fresh);
}

#[test]
fn successful_retry_replaces_the_failure() {
    let cache = ModelCache::new();
    let clock = Clock::new();
    assert!(cache.get_or_load("m", || clock.now(), fail).is_err());

    clock.advance(RETRY_INTERVAL);
    assert_eq!(cache.get_or_load("m", || clock.now(), |_| Ok(7)), Ok(7));
    clock.advance(RETRY_INTERVAL * 10);
    assert_eq!(
        cache.get_or_load("m", || clock.now(), unreachable_load),
        Ok(7)
    );
}

#[test]
fn success_is_never_retried() {
    let cache = ModelCache::new();
    let clock = Clock::new();
    assert_eq!(cache.get_or_load("m", || clock.now(), |_| Ok(1)), Ok(1));
    clock.advance(RETRY_INTERVAL * 1000);
    assert_eq!(
        cache.get_or_load("m", || clock.now(), unreachable_load),
        Ok(1)
    );
}

#[test]
fn names_are_cached_independently() {
    let cache = ModelCache::new();
    let clock = Clock::new();
    assert!(cache.get_or_load("a", || clock.now(), fail).is_err());
    assert_eq!(cache.get_or_load("b", || clock.now(), |_| Ok(2)), Ok(2));
    assert!(
        !cache
            .get_or_load("a", || clock.now(), unreachable_load)
            .unwrap_err()
            .fresh
    );
}

/// A slow load of one name does not block a lookup of another.
#[test]
fn a_load_in_flight_does_not_block_other_names() {
    let cache = ModelCache::new();
    let (started_tx, started_rx) = mpsc::channel();
    let (release_tx, release_rx) = mpsc::channel::<()>();
    std::thread::scope(|scope| {
        let cache = &cache;
        let slow = scope.spawn(move || {
            cache.get_or_load("slow", Instant::now, |_| {
                started_tx.send(()).unwrap();
                release_rx.recv().unwrap();
                Ok(1)
            })
        });
        started_rx.recv().unwrap();
        // "slow" is mid-load and holds its slot; "fast" must still load.
        assert_eq!(cache.get_or_load("fast", Instant::now, |_| Ok(2)), Ok(2));
        release_tx.send(()).unwrap();
        assert_eq!(slow.join().unwrap(), Ok(1));
    });
}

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

/// A clock that reads earlier than the recorded failure counts as no time
/// elapsed: the failure stays remembered and nothing panics.
#[test]
fn a_clock_behind_the_failure_keeps_it_remembered() {
    let cache = ModelCache::new();
    let failed_at = Instant::now() + RETRY_INTERVAL;
    assert!(cache.get_or_load("m", || failed_at, fail).is_err());
    let earlier = failed_at - Duration::from_secs(1);
    let again = cache
        .get_or_load("m", || earlier, unreachable_load)
        .unwrap_err();
    assert!(!again.fresh);
}

/// How long a test waits for a lookup that should finish while another load is
/// in flight. A regression makes the wait time out instead of hanging.
const NOT_BLOCKED: Duration = Duration::from_secs(10);

/// How long a test waits to confirm a lookup is still blocked. A pass never
/// depends on it being long enough; a slow machine can only miss a regression.
const STILL_BLOCKED: Duration = Duration::from_millis(200);

/// A slow load of one name does not block a lookup of another.
#[test]
fn a_load_in_flight_does_not_block_other_names() {
    let cache = ModelCache::new();
    let (started_tx, started_rx) = mpsc::channel();
    let (release_tx, release_rx) = mpsc::channel::<()>();
    let (fast_tx, fast_rx) = mpsc::channel();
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
        scope.spawn(move || {
            fast_tx
                .send(cache.get_or_load("fast", Instant::now, |_| Ok(2)))
                .unwrap()
        });
        let fast = fast_rx.recv_timeout(NOT_BLOCKED);
        release_tx.send(()).unwrap();
        assert_eq!(
            fast,
            Ok(Ok(2)),
            "a lookup of another name waited on the load"
        );
        assert_eq!(slow.join().unwrap(), Ok(1));
    });
}

/// A second lookup of a name whose load is in flight waits for that load and
/// shares its result: the loader runs once.
#[test]
fn a_load_in_flight_is_shared_by_lookups_of_the_same_name() {
    let cache = ModelCache::new();
    let calls = std::sync::atomic::AtomicUsize::new(0);
    let (started_tx, started_rx) = mpsc::channel();
    let (release_tx, release_rx) = mpsc::channel::<()>();
    let (second_tx, second_rx) = mpsc::channel();
    std::thread::scope(|scope| {
        let (cache, calls) = (&cache, &calls);
        let load = move |_: &str| {
            calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            Ok(1)
        };
        let first = scope.spawn(move || {
            cache.get_or_load("m", Instant::now, |name| {
                started_tx.send(()).unwrap();
                release_rx.recv().unwrap();
                load(name)
            })
        });
        started_rx.recv().unwrap();
        scope.spawn(move || {
            second_tx
                .send(cache.get_or_load("m", Instant::now, load))
                .unwrap()
        });
        // Release before asserting, so a failure reports instead of hanging.
        let waited = second_rx.recv_timeout(STILL_BLOCKED).is_err();
        release_tx.send(()).unwrap();
        assert!(
            waited,
            "the second lookup did not wait for the load in flight"
        );
        assert_eq!(first.join().unwrap(), Ok(1));
        assert_eq!(second_rx.recv_timeout(NOT_BLOCKED), Ok(Ok(1)));
    });
    assert_eq!(calls.load(std::sync::atomic::Ordering::SeqCst), 1);
}

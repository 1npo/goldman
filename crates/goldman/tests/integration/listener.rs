//! The server's sleep between failed pulls, which runs on the real clock.

use std::time::Duration;

use goldman::server::listener::{StopFlag, sleep_unless_stopped};

#[test]
fn a_stopped_server_does_not_sleep_through_a_pull_backoff() {
    let stop = StopFlag::default();
    stop.stop();
    let started = std::time::Instant::now();

    sleep_unless_stopped(&stop, Duration::from_mins(1));

    assert!(started.elapsed() < Duration::from_secs(1));
}

#[test]
fn stopping_wakes_a_backoff_sleep_early() {
    let stop = StopFlag::default();
    let stopper = {
        let stop = stop.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(20));
            stop.stop();
        })
    };
    let started = std::time::Instant::now();

    sleep_unless_stopped(&stop, Duration::from_mins(1));

    stopper.join().unwrap();
    assert!(started.elapsed() < Duration::from_secs(5));
}

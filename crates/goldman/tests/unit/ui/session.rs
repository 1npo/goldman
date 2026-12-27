use std::time::Duration;

use goldman::ui::session::Session;
use jiff::Timestamp;

fn at(minute: u32, second: u32) -> Timestamp {
    format!("2026-12-27T12:{minute:02}:{second:02}Z")
        .parse()
        .unwrap()
}

#[test]
fn a_session_goes_on_across_a_restart_of_the_server() {
    let mut session = Session::default();
    assert_eq!(session.resume(at(0, 0)), Duration::ZERO);
    session.live(at(0, 0));
    session.lost(at(10, 0));
    session.lost(at(10, 5)); // tried again meanwhile

    assert_eq!(session.resume(at(10, 20)), Duration::from_secs(620));
    session.live(at(10, 20));
    assert_eq!(session.resume(at(11, 0)), Duration::from_mins(11));
}

#[test]
fn a_long_break_starts_a_new_session() {
    let mut session = Session::default();
    session.live(at(0, 0));
    session.lost(at(10, 0));
    session.lost(at(15, 0));

    assert_eq!(session.resume(at(15, 1)), Duration::ZERO);
    session.live(at(15, 1));
    assert_eq!(session.resume(at(15, 31)), Duration::from_secs(30));
}

#[test]
fn a_clock_set_back_does_not_make_a_session_negative() {
    let mut session = Session::default();
    session.live(at(10, 0));
    assert_eq!(session.resume(at(5, 0)), Duration::ZERO);
}

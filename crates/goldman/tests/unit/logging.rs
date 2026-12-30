//! The log book: what it keeps, what it answers, and how it is followed.

use goldman::logging::{LogBook, LogEntry, LogStore, NewEntries, RecentLog, severity};
use jiff::Timestamp;

use crate::fakes::api::MemLog;

fn ts(text: &str) -> Timestamp {
    text.parse().unwrap()
}

mod log_book {
    use super::*;

    fn entry(time: &str, level: &str, message: &str) -> LogEntry {
        LogEntry {
            time: ts(time),
            level: level.to_owned(),
            message: message.to_owned(),
        }
    }

    fn book() -> LogBook {
        let book = LogBook::new(Box::new(MemLog::default()));
        book.record(&entry(
            "2026-12-16T07:00:00Z",
            "INFO",
            "Job report-daily started",
        ));
        book.record(&entry(
            "2026-12-16T07:00:02Z",
            "ERROR",
            "Job report-daily failed: SMTP down",
        ));
        book.record(&entry("2026-12-16T07:05:00Z", "DEBUG", "pulled 0 messages"));
        book.record(&entry("2026-12-16T07:10:00Z", "WARNING", "Retrying email"));
        book
    }

    #[test]
    fn the_default_level_leaves_out_debug() {
        let messages: Vec<String> = book()
            .query(100, "INFO", None, None)
            .into_iter()
            .map(|e| e.message)
            .collect();

        assert_eq!(
            messages,
            [
                "Job report-daily started",
                "Job report-daily failed: SMTP down",
                "Retrying email"
            ]
        );
    }

    #[test]
    fn a_level_keeps_that_level_and_worse() {
        let levels: Vec<String> = book()
            .query(100, "WARNING", None, None)
            .into_iter()
            .map(|e| e.level)
            .collect();

        assert_eq!(levels, ["ERROR", "WARNING"]);
    }

    #[test]
    fn the_limit_keeps_the_newest_oldest_first() {
        let messages: Vec<String> = book()
            .query(2, "DEBUG", None, None)
            .into_iter()
            .map(|e| e.message)
            .collect();

        assert_eq!(messages, ["pulled 0 messages", "Retrying email"]);
    }

    #[test]
    fn since_leaves_out_older_entries() {
        let entries = book().query(100, "INFO", Some(ts("2026-12-16T07:00:01Z")), None);

        assert_eq!(entries.len(), 2);
    }

    #[test]
    fn lines_that_are_not_entries_are_skipped() {
        let log = MemLog::default();
        log.0.lock().unwrap().push("garbage".to_owned());
        let book = LogBook::new(Box::new(log));
        book.record(&entry("2026-12-16T07:00:00Z", "INFO", "kept"));

        assert_eq!(book.query(10, "INFO", None, None).len(), 1);
    }

    #[test]
    fn severity_orders_the_levels() {
        assert!(severity("DEBUG") < severity("INFO"));
        assert!(severity("INFO") < severity("WARNING"));
        assert!(severity("WARNING") < severity("ERROR"));
    }
}

mod following {

    use super::*;

    fn write(book: &LogBook, level: &str, message: &str) {
        book.record(&LogEntry {
            time: ts("2026-12-27T12:00:00Z"),
            level: level.to_owned(),
            message: message.to_owned(),
        });
    }

    fn messages(new: &NewEntries) -> Vec<&str> {
        new.entries.iter().map(|e| e.message.as_str()).collect()
    }

    #[test]
    fn a_follower_gets_what_is_kept_then_only_what_is_new_at_its_level() {
        let book = LogBook::new(Box::new(RecentLog::new(10)));
        for message in ["a", "b", "c"] {
            write(&book, "INFO", message);
        }

        let (kept, mut tail) = book.follow(2, "INFO");
        assert_eq!(
            kept.iter().map(|e| e.message.as_str()).collect::<Vec<_>>(),
            ["b", "c"]
        );
        assert!(tail.take().is_empty());

        write(&book, "ERROR", "d");
        write(&book, "DEBUG", "noise");
        write(&book, "INFO", "e");
        assert_eq!(messages(&tail.take()), ["d", "e"]);
        assert!(tail.take().is_empty());
    }

    #[test]
    fn a_follower_that_falls_behind_hears_how_many_it_missed() {
        let book = LogBook::new(Box::new(RecentLog::new(10)));
        let (_, mut tail) = book.follow(10, "DEBUG");
        for i in 0..2050 {
            write(&book, "DEBUG", &i.to_string());
        }

        let new = tail.take();
        assert_eq!(new.missed, 2);
        assert_eq!(new.entries.len(), 2048);
        assert_eq!(new.entries[0].message, "2");
    }

    #[test]
    fn nothing_is_lost_or_repeated_when_a_follower_starts_amid_writing() {
        let book = std::sync::Arc::new(LogBook::new(Box::new(RecentLog::new(1000))));
        let writer = std::thread::spawn({
            let book = std::sync::Arc::clone(&book);
            move || (0..500).for_each(|i| write(&book, "INFO", &i.to_string()))
        });
        let (mut all, mut tail) = book.follow(1000, "INFO");
        writer.join().unwrap();
        all.extend(tail.take().entries);

        let numbers: Vec<usize> = all.iter().map(|e| e.message.parse().unwrap()).collect();
        assert_eq!(numbers, (0..500).collect::<Vec<_>>());
    }
}

#[test]
fn the_apps_log_keeps_only_the_newest_lines() {
    let log = RecentLog::new(2);
    for line in ["a", "b", "c"] {
        log.append(line);
    }
    assert_eq!(log.lines(), ["b", "c"]);
}

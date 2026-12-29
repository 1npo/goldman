//! The API client over a scripted transport: requests, errors, the version check, and
//! the event stream.

use std::io::Cursor;

use goldman::Error;
use goldman::client::{CALL_TIMEOUT, Client, EventStream, Method, ServerEvent};
use serde_json::{Value, json};

use crate::fakes::remote::{Answer, ScriptedTransport};

fn client(transport: &ScriptedTransport) -> Client {
    Client::new(Box::new(transport.clone()), "tok-1".to_owned())
}

mod requests {
    use super::*;

    #[test]
    fn get_sends_the_path_and_token_and_parses_the_json() {
        let transport = ScriptedTransport::default();
        transport.answer(Answer::json(200, r#"{"device": "laptop"}"#));

        let about: Value = client(&transport).get("/about?x=1").unwrap();

        assert_eq!(about, json!({"device": "laptop"}));
        let sent = &transport.sent()[0];
        assert_eq!(
            (sent.method, sent.path.as_str(), sent.token.as_str()),
            (Method::Get, "/about?x=1", "tok-1")
        );
        assert_eq!(sent.body, None);
        assert_eq!(sent.timeout, Some(CALL_TIMEOUT));
    }

    #[test]
    fn post_and_put_send_json_bodies() {
        let transport = ScriptedTransport::default();
        transport
            .answer(Answer::json(200, "{}"))
            .answer(Answer::json(200, "{}"));
        let c = client(&transport);

        let _: Value = c.post("/sync", &json!({"refresh": true})).unwrap();
        let _: Value = c.put("/budgets", &json!({"cap": "5"})).unwrap();

        let sent = transport.sent();
        assert_eq!(sent[0].method, Method::Post);
        assert_eq!(
            sent[0].body,
            Some((
                "application/json".to_owned(),
                br#"{"refresh":true}"#.to_vec()
            ))
        );
        assert_eq!(sent[1].method, Method::Put);
    }

    #[test]
    fn upload_sends_raw_bytes() {
        let transport = ScriptedTransport::default();
        transport.answer(Answer::json(200, "{}"));

        let _: Value = client(&transport)
            .upload("/import/amazon", vec![1, 2, 3])
            .unwrap();

        assert_eq!(
            transport.sent()[0].body,
            Some(("application/octet-stream".to_owned(), vec![1, 2, 3]))
        );
    }

    #[test]
    fn delete_sends_no_body() {
        let transport = ScriptedTransport::default();
        transport.answer(Answer::json(200, "{}"));

        let _: Value = client(&transport).delete("/links/3").unwrap();

        let sent = &transport.sent()[0];
        assert_eq!((sent.method, &sent.body), (Method::Delete, &None));
    }
}

mod errors {
    use super::*;

    #[test]
    fn an_api_error_carries_status_code_and_message() {
        let transport = ScriptedTransport::default();
        transport.answer(Answer::json(
            404,
            r#"{"error": {"code": "not_found", "message": "No budget category 'Food'"}}"#,
        ));

        let err = client(&transport).get::<Value>("/budgets").unwrap_err();

        let Error::Api {
            status,
            code,
            message,
        } = &err
        else {
            panic!("{err:?}")
        };
        assert_eq!((*status, code.as_str()), (404, "not_found"));
        assert_eq!(message, "No budget category 'Food'");
        assert_eq!(err.to_string(), "No budget category 'Food'");
    }

    #[test]
    fn an_error_without_the_api_shape_names_the_status() {
        let transport = ScriptedTransport::default();
        transport.answer(Answer::json(502, "Bad Gateway"));

        let err = client(&transport).get::<Value>("/about").unwrap_err();

        assert_eq!(err.to_string(), "The server answered with HTTP status 502");
    }

    #[test]
    fn a_network_failure_is_passed_on() {
        let transport = ScriptedTransport::default();
        transport.fail("Cannot reach the server at https://h:1: cannot connect");

        let err = client(&transport).get::<Value>("/about").unwrap_err();

        assert!(matches!(err, Error::Client(_)));
        assert_eq!(
            err.to_string(),
            "Cannot reach the server at https://h:1: cannot connect"
        );
    }

    #[test]
    fn an_answer_of_the_wrong_shape_is_a_client_error() {
        #[derive(serde::Deserialize, Debug)]
        struct PathAnswer {
            #[allow(dead_code)]
            path: String,
        }
        let transport = ScriptedTransport::default();
        transport.answer(Answer::json(200, r#"{"path": 3}"#));

        let err = client(&transport)
            .get::<PathAnswer>("/db/path")
            .unwrap_err();

        assert!(
            err.to_string()
                .starts_with("The server's answer to GET /db/path is not what this client expects"),
            "{err}"
        );
    }
}

mod versions {
    use super::*;

    #[test]
    fn a_server_of_a_newer_api_is_refused_and_this_machine_should_upgrade() {
        let transport = ScriptedTransport::default();
        transport.answer(Answer::versions(200, "{}", "9.0.0", "3"));

        let err = client(&transport).get::<Value>("/about").unwrap_err();

        assert_eq!(
            err.to_string(),
            "The server speaks API v3 and this client speaks API v2: upgrade goldman on this machine"
        );
    }

    #[test]
    fn a_server_of_an_older_api_is_refused_and_should_upgrade() {
        let transport = ScriptedTransport::default();
        transport.answer(Answer::versions(200, "{}", "0.38.0", "1"));

        let err = client(&transport).get::<Value>("/about").unwrap_err();

        assert_eq!(
            err.to_string(),
            "The server speaks API v1 and this client speaks API v2: upgrade goldman on the server"
        );
    }

    #[test]
    fn the_api_version_is_checked_on_error_answers_too() {
        let transport = ScriptedTransport::default();
        transport.answer(Answer::versions(
            404,
            r#"{"error": {"code": "not_found", "message": "No such endpoint"}}"#,
            "9.0.0",
            "3",
        ));

        let err = client(&transport).get::<Value>("/new-thing").unwrap_err();

        assert!(
            err.to_string().starts_with("The server speaks API v3"),
            "{err}"
        );
    }

    #[test]
    fn an_answer_without_an_api_version_is_refused() {
        let transport = ScriptedTransport::default();
        transport.answer(Answer::bare(200, "{}"));

        let err = client(&transport).get::<Value>("/about").unwrap_err();

        assert_eq!(
            err.to_string(),
            "The server did not say which API version it speaks; is it a goldman server?"
        );
    }

    #[test]
    fn another_app_version_is_noted_once() {
        let transport = ScriptedTransport::default();
        transport
            .answer(Answer::versions(200, "{}", "9.9.9", "2"))
            .answer(Answer::versions(200, "{}", "9.9.9", "2"));
        let c = client(&transport);

        let _: Value = c.get("/about").unwrap();
        let _: Value = c.get("/about").unwrap();

        assert_eq!(
            c.take_notice(),
            Some(format!(
                "note: the server runs goldman 9.9.9 and this client {}",
                env!("CARGO_PKG_VERSION")
            ))
        );
        assert_eq!(c.take_notice(), None);
    }

    #[test]
    fn each_answer_carries_its_own_notes() {
        let transport = ScriptedTransport::default();
        transport
            .answer(Answer::versions(200, "1", "9.9.9", "2"))
            .answer(Answer::versions(200, "2", "9.9.9", "2"))
            .answer(Answer::json(200, "3"));
        let c = client(&transport);
        let note = Some(format!(
            "note: the server runs goldman 9.9.9 and this client {}",
            env!("CARGO_PKG_VERSION")
        ));

        // Not taken between the calls, as when several are under way at once.
        let answers: Vec<_> = (0..3)
            .map(|_| c.answer(Method::Get, "/about", None::<&Value>).unwrap())
            .collect();

        assert_eq!(
            answers,
            [(json!(1), note.clone()), (json!(2), note), (json!(3), None)]
        );
        assert_eq!(c.take_notice(), None);
    }

    #[test]
    fn the_same_app_version_says_nothing() {
        let transport = ScriptedTransport::default();
        transport.answer(Answer::json(200, "{}"));
        let c = client(&transport);

        let _: Value = c.get("/about").unwrap();

        assert_eq!(c.take_notice(), None);
    }
}

mod events {
    use super::*;

    fn stream(text: &str) -> EventStream {
        EventStream::new(Box::new(Cursor::new(text.as_bytes().to_vec())))
    }

    fn event(name: &str, data: &str) -> ServerEvent {
        ServerEvent {
            name: name.to_owned(),
            data: data.to_owned(),
        }
    }

    #[test]
    fn frames_become_events_in_order() {
        let events: Vec<ServerEvent> = stream(
            "event: hello\ndata: {\"type\":\"hello\"}\n\n\
             event: budget_changed\ndata: {\"type\":\"budget_changed\"}\n\n",
        )
        .map(Result::unwrap)
        .collect();

        assert_eq!(
            events,
            [
                event("hello", r#"{"type":"hello"}"#),
                event("budget_changed", r#"{"type":"budget_changed"}"#)
            ]
        );
    }

    #[test]
    fn keep_alive_comments_and_unnamed_frames_are_skipped() {
        let events: Vec<ServerEvent> =
            stream(":\n\n: keep-alive\n\ndata: orphan\n\nevent: job_finished\r\ndata:{}\r\n\r\n")
                .map(Result::unwrap)
                .collect();

        assert_eq!(events, [event("job_finished", "{}")]);
    }

    #[test]
    fn data_over_several_lines_is_joined() {
        let mut events = stream("event: x\ndata: a\ndata: b\n\n");

        assert_eq!(events.next().unwrap().unwrap(), event("x", "a\nb"));
        assert!(events.next().is_none());
    }

    #[test]
    fn a_frame_cut_off_by_the_end_is_dropped() {
        assert!(stream("event: hello\ndata: {}\n").next().is_none());
    }

    #[test]
    fn the_client_opens_the_stream_without_a_timeout() {
        let transport = ScriptedTransport::default();
        transport.answer(Answer::json(200, "event: hello\ndata: {}\n\n"));

        let mut events = client(&transport)
            .events(std::time::Duration::from_secs(90))
            .unwrap();

        assert_eq!(events.next().unwrap().unwrap(), event("hello", "{}"));
        let sent = &transport.sent()[0];
        assert_eq!(
            (sent.path.as_str(), sent.timeout),
            ("/events?connected_for=90", None)
        );
    }
}

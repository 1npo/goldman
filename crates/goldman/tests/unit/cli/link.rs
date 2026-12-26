//! `goldman link` and its subcommands, from `test_link_cli.py` and `test_link_server.py`:
//! what each prints and changes in the server's token store, and the local page's
//! guards and calls. The server runs the real `Services` over a fake Plaid and token
//! store, which hold `item-1` at First Platypus Bank in the sandbox.

use std::sync::Arc;

use axum::body::Body;
use axum::http::{Request, header};
use goldman::config::PlaidEnvironment;
use goldman::secrets::Secret;
use goldman::services::plaid::ItemInfo;
use goldman::services::tokens::{TokenAccount, TokenEntry};
use hyper::service::Service as _;
use hyper_util::service::TowerToHyperService;
use serde_json::{Value, json};

use super::{Machine, Run};
use crate::fakes::host::SESSION_KEY;
use crate::fakes::plaid::{FAKE_ACCESS_TOKEN, account_info};
use crate::fakes::services::{Rig, Setup, setup};
use crate::support::t0;

fn machine() -> (Machine, Arc<Rig>) {
    let Setup { rig, services, .. } = setup(false);
    (Machine::connected_with(Arc::new(services)), rig)
}

fn ok(run: &Run) -> &str {
    assert_eq!((run.code, run.stderr.as_str()), (0, ""), "{run:?}");
    &run.stdout
}

fn failed(run: &Run) -> &str {
    assert_eq!(run.code, 1, "{run:?}");
    &run.stderr
}

fn stored(rig: &Rig) -> Vec<String> {
    rig.linked
        .lock()
        .unwrap()
        .as_ref()
        .unwrap()
        .iter()
        .map(|e| e.item_id.clone())
        .collect()
}

mod list {
    use super::*;

    #[test]
    fn lists_items_with_their_accounts_and_the_day_they_were_linked() {
        let (machine, rig) = machine();
        let mut linked = rig.linked.lock().unwrap();
        let entry = &mut linked.as_mut().unwrap()[0];
        entry.linked_at = Some(t0());
        entry.accounts = vec![
            TokenAccount {
                account_id: "acc-1".to_owned(),
                name: Some("Checking".to_owned()),
                mask: Some("1111".to_owned()),
                ..TokenAccount::default()
            },
            TokenAccount {
                account_id: "acc-2".to_owned(),
                ..TokenAccount::default()
            },
        ];
        drop(linked);

        let run = machine.run(&["link", "list"]);

        assert_eq!(
            ok(&run),
            "ITEM    INSTITUTION          ACCOUNTS                LINKED\n\
             item-1  First Platypus Bank  Checking (1111), acc-2  2026-11-21\n"
        );
    }

    #[test]
    fn an_item_without_details_shows_what_is_missing() {
        let (machine, _) = machine();

        let run = machine.run(&["link", "list"]);

        assert_eq!(
            ok(&run),
            "ITEM    INSTITUTION          ACCOUNTS        LINKED\n\
             item-1  First Platypus Bank  (not recorded)  -\n"
        );
    }

    #[test]
    fn nothing_linked_says_to_link() {
        let (machine, rig) = machine();
        *rig.linked.lock().unwrap() = Ok(Vec::new());

        let run = machine.run(&["link", "list"]);

        assert_eq!(ok(&run), "No sandbox Items are linked. Run goldman link.\n");
    }

    #[test]
    fn an_unreadable_token_store_fails() {
        let (machine, rig) = machine();
        *rig.linked.lock().unwrap() = Err("the store is locked".to_owned());

        let run = machine.run(&["link", "list"]);

        assert_eq!(run.code, 1, "{run:?}");
        assert!(run.stderr.starts_with("error: "), "{run:?}");
    }
}

mod import {
    use super::*;

    const FILE: &str = "/m/tokens.json";

    /// A Quickstart file with `item-1` (already linked) and `item-new`.
    fn put_file(machine: &Machine, extra: &str) {
        machine.fs.put(
            FILE,
            &format!(
                r#"{{"items": {{
                    "item-1": {{"access_token": "access-1", "environment": "sandbox"}},
                    "item-new": {{"access_token": "access-new", "environment": "sandbox",
                                  "institution_name": "Tiny Bank"}}{extra}
                }}}}"#
            ),
        );
    }

    const TABLE: &str = "ITEM      ENVIRONMENT  INSTITUTION  LINKED\n\
                         item-new  sandbox      Tiny Bank    -\n";

    #[test]
    fn imports_the_new_items_after_asking_and_looks_up_their_details() {
        let (machine, rig) = machine();
        put_file(&machine, "");
        rig.plaid.script_item(
            "access-new",
            ItemInfo {
                item_id: "item-new".to_owned(),
                institution_id: Some("ins_9".to_owned()),
                error_code: None,
            },
        );
        rig.plaid.script_institution("Tiny Bank of Utah");
        rig.plaid
            .set_accounts("access-new", vec![account_info("acc-9")]);

        let run = machine.run_with_input(&["link", "import", FILE], "y\n");

        assert_eq!(
            ok(&run),
            format!(
                "1 Item(s) already in the the fake store; skipping them.\n{TABLE}\
                 Import these 1 Item(s) into the the fake store? [y/N]: Imported 1 Item(s).\n"
            )
        );
        assert_eq!(stored(&rig), ["item-1", "item-new"]);
        let linked = rig.linked.lock().unwrap();
        let new = &linked.as_ref().unwrap()[1];
        assert_eq!(new.institution_name.as_deref(), Some("Tiny Bank of Utah"));
        assert_eq!(new.accounts.len(), 1);
    }

    #[test]
    fn a_no_imports_nothing_and_exits_1() {
        let (machine, rig) = machine();
        put_file(&machine, "");

        let run = machine.run_with_input(&["link", "import", FILE], "n\n");

        assert_eq!(run.code, 1, "{run:?}");
        assert_eq!(stored(&rig), ["item-1"]);
    }

    #[test]
    fn yes_skips_the_question_and_lookup_problems_are_warnings() {
        let (machine, rig) = machine();
        put_file(&machine, "");

        let run = machine.run(&["link", "import", FILE, "--yes"]);

        assert_eq!(run.code, 0, "{run:?}");
        assert!(!run.stdout.contains("[y/N]"));
        assert!(run.stdout.ends_with("Imported 1 Item(s).\n"));
        assert_eq!(
            run.stderr,
            "item-new: Could not look up account details (the link is saved): \
             Plaid item/get failed (ITEM_NOT_FOUND)\n"
        );
        assert_eq!(stored(&rig), ["item-1", "item-new"]);
    }

    #[test]
    fn items_of_another_environment_are_imported_but_not_looked_up() {
        let (machine, rig) = machine();
        put_file(
            &machine,
            r#", "item-prod": {"access_token": "access-prod", "environment": "production"}"#,
        );

        let run = machine.run(&["link", "import", FILE, "-y"]);

        assert_eq!(run.code, 0, "{run:?}");
        assert!(run.stdout.ends_with("Imported 2 Item(s).\n"), "{run:?}");
        assert_eq!(stored(&rig), ["item-1", "item-new", "item-prod"]);
        let looked_up: Vec<String> = rig
            .plaid
            .called("get_item")
            .into_iter()
            .map(|(token, _)| token)
            .collect();
        assert_eq!(looked_up, ["access-new"]);
    }

    #[test]
    fn a_locked_plaid_secret_skips_the_lookup() {
        let (machine, rig) = machine();
        put_file(&machine, "");
        *rig.plaid_locked.lock().unwrap() = true;

        let run = machine.run(&["link", "import", FILE, "-y"]);

        assert_eq!(run.code, 0, "{run:?}");
        assert!(
            run.stderr
                .starts_with("Skipped looking up account details: "),
            "{run:?}"
        );
        assert_eq!(stored(&rig), ["item-1", "item-new"]);
    }

    #[test]
    fn nothing_new_says_so() {
        let (machine, _) = machine();
        machine.fs.put(
            FILE,
            r#"{"items": {"item-1": {"access_token": "a", "environment": "sandbox"}}}"#,
        );

        let run = machine.run(&["link", "import", FILE]);

        assert_eq!(
            ok(&run),
            "1 Item(s) already in the the fake store; skipping them.\nNothing to import.\n"
        );
    }

    #[test]
    fn a_file_that_is_not_json_is_named_in_the_error() {
        let (machine, _) = machine();
        machine.fs.put(FILE, "not json");

        let run = machine.run(&["link", "import", FILE]);

        assert_eq!(failed(&run), "error: /m/tokens.json is not valid JSON\n");
    }

    #[test]
    fn a_missing_file_cannot_be_read() {
        let (machine, _) = machine();

        let run = machine.run(&["link", "import", FILE]);

        assert!(
            failed(&run).starts_with("error: Cannot read /m/tokens.json: "),
            "{run:?}"
        );
    }
}

mod remove {
    use super::*;

    #[test]
    fn removes_the_item_at_plaid_and_from_the_store_after_asking() {
        let (machine, rig) = machine();

        let run = machine.run_with_input(&["link", "remove", "item-1"], "y\n");

        assert_eq!(
            ok(&run),
            "Remove First Platypus Bank (item-1)? It is deleted at Plaid and cannot be \
             undone. [y/N]: Removed First Platypus Bank (item-1).\n"
        );
        assert!(stored(&rig).is_empty());
        assert_eq!(rig.plaid.called("remove_item").len(), 1);
    }

    #[test]
    fn a_no_keeps_it_and_exits_1() {
        let (machine, rig) = machine();

        let run = machine.run_with_input(&["link", "remove", "item-1"], "\n");

        assert_eq!(run.code, 1, "{run:?}");
        assert_eq!(stored(&rig), ["item-1"]);
        assert!(rig.plaid.called("remove_item").is_empty());
    }

    #[test]
    fn yes_does_not_ask() {
        let (machine, rig) = machine();

        let run = machine.run(&["link", "remove", "item-1", "-y"]);

        assert_eq!(ok(&run), "Removed First Platypus Bank (item-1).\n");
        assert!(stored(&rig).is_empty());
    }

    #[test]
    fn an_unknown_item_is_not_found() {
        let (machine, _) = machine();

        let run = machine.run(&["link", "remove", "nope", "-y"]);

        assert_eq!(
            failed(&run),
            "error: No sandbox Item nope (see goldman link list)\n"
        );
    }
}

#[test]
fn reset_login_makes_plaid_break_the_login() {
    let (machine, rig) = machine();

    let run = machine.run(&["link", "reset-login", "item-1"]);

    assert_eq!(
        ok(&run),
        "item-1 now needs a new login. Use Fix login in goldman link or the app's Institutions.\n"
    );
    assert_eq!(
        rig.plaid.called("sandbox_reset_login"),
        [(FAKE_ACCESS_TOKEN.to_owned(), None)]
    );
}

mod page {
    use super::*;

    const ORIGIN: &str = "127.0.0.1:8765";

    #[test]
    fn link_serves_the_page_and_prints_where_until_stopped() {
        let (machine, _) = machine();

        let run = machine.run(&["link"]);

        assert_eq!(
            ok(&run),
            format!(
                "goldman link (SANDBOX) on http://127.0.0.1:8765/?k={SESSION_KEY}\n\
                 From another machine: ssh -L 8765:127.0.0.1:8765 server-box, then open \
                 the URL above.\nPress Ctrl-C to stop.\n\nStopped.\n"
            )
        );
        assert_eq!(*machine.host.served.lock().unwrap(), [8765]);
        assert!(machine.host.opened.lock().unwrap().is_empty());
    }

    #[test]
    fn open_opens_the_url_in_a_browser() {
        let (machine, _) = machine();

        machine.run(&["link", "--open"]);

        assert_eq!(
            *machine.host.opened.lock().unwrap(),
            [format!("http://127.0.0.1:8765/?k={SESSION_KEY}")]
        );
    }

    #[test]
    fn a_taken_port_fails() {
        let (machine, _) = machine();
        *machine.host.port_taken.lock().unwrap() = true;

        let run = machine.run(&["link"]);

        assert_eq!(
            failed(&run),
            "error: Cannot listen on 127.0.0.1:8765: Address already in use\n"
        );
    }

    /// What came back from the page.
    struct Reply {
        status: u16,
        headers: axum::http::HeaderMap,
        body: String,
    }

    impl Reply {
        fn json(&self) -> Value {
            serde_json::from_str(&self.body).unwrap()
        }
    }

    /// Serves the page with `link`, then sends it `request`.
    fn call(machine: &Machine, request: Request<Body>) -> Reply {
        if machine.host.page.lock().unwrap().is_none() {
            assert_eq!(machine.run(&["link"]).code, 0);
        }
        let service = TowerToHyperService::new(machine.host.page());
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        runtime.block_on(async {
            let response = service.call(request).await.unwrap();
            let status = response.status().as_u16();
            let headers = response.headers().clone();
            let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
                .await
                .unwrap();
            Reply {
                status,
                headers,
                body: String::from_utf8(bytes.to_vec()).unwrap(),
            }
        })
    }

    fn get(machine: &Machine, uri: &str, host: &str) -> Reply {
        call(
            machine,
            Request::get(uri)
                .header(header::HOST, host)
                .body(Body::empty())
                .unwrap(),
        )
    }

    fn api(machine: &Machine, path: &str, body: &str) -> Reply {
        call(
            machine,
            Request::post(path)
                .header(header::HOST, ORIGIN)
                .header("x-goldman-key", SESSION_KEY)
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(body.to_owned()))
                .unwrap(),
        )
    }

    #[test]
    fn the_page_lists_the_items_and_sets_the_session_cookie() {
        let (machine, _) = machine();

        let reply = get(&machine, &format!("/?k={SESSION_KEY}"), ORIGIN);

        assert_eq!(reply.status, 200, "{}", reply.body);
        assert!(reply.body.contains("<h2>First Platypus Bank</h2>"));
        assert!(reply.body.contains(r#"data-item-id="item-1""#));
        assert!(reply.body.contains(">SANDBOX</span>"));
        assert_eq!(
            reply.headers[header::SET_COOKIE],
            format!("goldman_link={SESSION_KEY}; HttpOnly; SameSite=Lax; Path=/")
        );
        assert_eq!(reply.headers["x-frame-options"], "DENY");
        assert_eq!(reply.headers["cache-control"], "no-store");
        assert_eq!(reply.headers["referrer-policy"], "no-referrer");
        assert_eq!(reply.headers["x-content-type-options"], "nosniff");
        assert!(!reply.body.contains(FAKE_ACCESS_TOKEN));
    }

    #[test]
    fn each_card_lists_its_accounts_with_their_type_and_mask() {
        let (machine, rig) = machine();
        rig.linked.lock().unwrap().as_mut().unwrap()[0].accounts = vec![
            TokenAccount {
                account_id: "acc-1".to_owned(),
                name: Some("Plaid Checking".to_owned()),
                mask: Some("0000".to_owned()),
                kind: Some("depository".to_owned()),
                subtype: Some("checking".to_owned()),
                ..TokenAccount::default()
            },
            TokenAccount {
                account_id: "acc-2".to_owned(),
                kind: Some("loan".to_owned()),
                ..TokenAccount::default()
            },
        ];

        let reply = get(&machine, &format!("/?k={SESSION_KEY}"), ORIGIN);

        // Whitespace between tags is layout, not content.
        let body = reply
            .body
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .replace("> <", "><");
        assert!(
            body.contains(concat!(
                r#"<table class="accounts"><thead><tr><th>Account</th><th>Type</th>"#,
                r#"<th class="mask">Number</th></tr></thead><tbody>"#,
                r#"<tr><td>Plaid Checking</td><td class="type">checking</td>"#,
                r#"<td class="mask">•••• 0000</td></tr>"#,
                r#"<tr><td>acc-2</td><td class="type">loan</td><td class="mask"></td></tr>"#,
                r#"</tbody></table>"#,
            )),
            "{body}"
        );
    }

    #[test]
    fn the_status_is_a_subtitle_under_the_name_until_the_script_fills_it_in() {
        let (machine, rig) = machine();
        rig.linked.lock().unwrap().as_mut().unwrap()[0].linked_at = Some(t0());

        let reply = get(&machine, &format!("/?k={SESSION_KEY}"), ORIGIN);

        let body = reply
            .body
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .replace("> <", "><");
        assert!(
            body.contains(concat!(
                r#"<h2>First Platypus Bank</h2><p class="subtitle">Linked 2026-11-21 · "#,
                r#"<span class="status checking">Checking…</span></p>"#,
                r#"<p class="status-hint" hidden></p>"#,
            )),
            "{body}"
        );
    }

    #[test]
    fn a_card_without_accounts_says_none_were_recorded() {
        let (machine, _) = machine();

        let reply = get(&machine, &format!("/?k={SESSION_KEY}"), ORIGIN);

        assert!(
            reply
                .body
                .contains(r#"<p class="meta">No accounts recorded</p>"#),
            "{}",
            reply.body
        );
    }

    #[test]
    fn the_cookie_opens_the_page_too_and_localhost_is_allowed() {
        let (machine, _) = machine();

        let reply = call(
            &machine,
            Request::get("/")
                .header(header::HOST, "localhost:8765")
                .header(
                    header::COOKIE,
                    format!("other=1; goldman_link={SESSION_KEY}"),
                )
                .body(Body::empty())
                .unwrap(),
        );

        assert_eq!(reply.status, 200, "{}", reply.body);
    }

    #[test]
    fn names_from_plaid_are_escaped_in_the_html_and_the_script() {
        let (machine, rig) = machine();
        rig.linked.lock().unwrap().as_mut().unwrap()[0].institution_name =
            Some("<script>alert(1)</script>".to_owned());

        let reply = get(&machine, &format!("/?k={SESSION_KEY}"), ORIGIN);

        assert!(!reply.body.contains("<script>alert"), "{}", reply.body);
        assert!(
            reply.body.contains("<h2>&lt;script&gt;alert(1)&lt;"),
            "{}",
            reply.body
        );
        let escaped = r"\u003cscript\u003ealert(1)\u003c/script\u003e";
        assert!(reply.body.contains(escaped), "{}", reply.body);
    }

    #[test]
    fn another_host_is_refused() {
        let (machine, _) = machine();

        let reply = get(&machine, &format!("/?k={SESSION_KEY}"), "evil.example:8765");

        assert_eq!(reply.status, 403);
        assert_eq!(
            reply.json()["error"]["message"],
            "Wrong host. Open http://127.0.0.1:8765/ (the tunnel must use the same port)."
        );
    }

    #[test]
    fn the_page_without_the_key_is_refused() {
        let (machine, _) = machine();

        for uri in ["/", "/?k=wrong"] {
            let reply = get(&machine, uri, ORIGIN);

            assert_eq!(reply.status, 403);
            assert_eq!(
                reply.json()["error"]["message"],
                "Open the URL that goldman link printed (it has ?k=...)."
            );
        }
    }

    #[test]
    fn an_api_call_needs_the_key_in_its_header() {
        let (machine, _) = machine();

        let reply = call(
            &machine,
            Request::post(format!("/api/status?k={SESSION_KEY}"))
                .header(header::HOST, ORIGIN)
                .header(header::COOKIE, format!("goldman_link={SESSION_KEY}"))
                .body(Body::from("{}"))
                .unwrap(),
        );

        assert_eq!(reply.status, 403);
        assert_eq!(
            reply.json()["error"]["message"],
            "Missing or wrong session key"
        );
    }

    #[test]
    fn status_asks_plaid_about_each_item() {
        let (machine, rig) = machine();
        rig.plaid.script_item(
            FAKE_ACCESS_TOKEN,
            ItemInfo {
                item_id: "item-1".to_owned(),
                institution_id: None,
                error_code: Some("ITEM_LOGIN_REQUIRED".to_owned()),
            },
        );

        let reply = api(&machine, "/api/status", "{}");

        assert_eq!(
            reply.json(),
            json!({"items": [{"item_id": "item-1", "status": "ITEM_LOGIN_REQUIRED"}]})
        );
    }

    #[test]
    fn a_link_token_comes_from_the_server() {
        let (machine, rig) = machine();

        let new = api(&machine, "/api/link_token", "{}");
        let fix = api(&machine, "/api/link_token", r#"{"item_id": "item-1"}"#);

        assert_eq!(new.json(), json!({"link_token": "link-sandbox-1"}));
        assert_eq!(fix.json(), json!({"link_token": "link-sandbox-1"}));
        let tokens: Vec<String> = rig
            .plaid
            .called("create_link_token")
            .into_iter()
            .map(|(t, _)| t)
            .collect();
        assert_eq!(tokens, ["", FAKE_ACCESS_TOKEN]);
    }

    #[test]
    fn a_finished_link_is_exchanged_and_saved() {
        let (machine, rig) = machine();
        rig.plaid.script_exchange("item-2", "access-2");

        let reply = api(
            &machine,
            "/api/exchange",
            r#"{"public_token": "public-1", "metadata": {"institution": {"institution_id": "ins_2", "name": "Second Bank"}}, "replaces": []}"#,
        );

        assert_eq!(reply.status, 200, "{}", reply.body);
        assert_eq!(reply.json()["institution_name"], "Second Bank");
        assert_eq!(stored(&rig), ["item-1", "item-2"]);
    }

    #[test]
    fn duplicates_are_items_at_the_same_institution() {
        let (machine, _) = machine();

        let reply = api(
            &machine,
            "/api/duplicates",
            r#"{"metadata": {"institution": {"institution_id": "ins_1"}}}"#,
        );

        assert_eq!(reply.json()["duplicates"][0]["item_id"], "item-1");
    }

    #[test]
    fn a_fixed_login_refreshes_the_accounts() {
        let (machine, rig) = machine();
        rig.plaid
            .set_accounts(FAKE_ACCESS_TOKEN, vec![account_info("acc-1")]);

        let reply = api(&machine, "/api/update_done", r#"{"item_id": "item-1"}"#);

        assert_eq!(reply.json(), json!({"item_id": "item-1", "warnings": []}));
        let linked = rig.linked.lock().unwrap();
        let entry: &TokenEntry = &linked.as_ref().unwrap()[0];
        assert_eq!(entry.accounts.len(), 1);
        assert_eq!(entry.updated_at, Some(t0()));
    }

    #[test]
    fn remove_removes_and_an_unknown_item_is_the_servers_404() {
        let (machine, rig) = machine();

        let unknown = api(&machine, "/api/remove", r#"{"item_id": "nope"}"#);
        let removed = api(&machine, "/api/remove", r#"{"item_id": "item-1"}"#);

        assert_eq!(unknown.status, 404);
        assert_eq!(
            unknown.json()["error"]["message"],
            "No sandbox Item nope (see goldman link list)"
        );
        assert_eq!(removed.json(), json!({"item_id": "item-1"}));
        assert!(stored(&rig).is_empty());
    }

    #[test]
    fn a_bad_body_is_a_400() {
        let (machine, _) = machine();

        let not_object = api(&machine, "/api/remove", "[]");
        let no_id = api(&machine, "/api/update_done", r#"{"item_id": ""}"#);

        assert_eq!(not_object.status, 400);
        assert_eq!(
            not_object.json()["error"]["message"],
            "The request body must be a JSON object"
        );
        assert_eq!(no_id.status, 400);
        assert_eq!(
            no_id.json()["error"]["message"],
            "item_id must be a non-empty string"
        );
    }

    #[test]
    fn the_secret_store_never_reaches_the_page() {
        let (machine, rig) = machine();
        rig.linked.lock().unwrap().as_mut().unwrap()[0] = TokenEntry {
            institution_name: Some("Bank".to_owned()),
            ..TokenEntry::new(
                "item-1",
                Secret::new("access-secret-xyz".to_owned()),
                PlaidEnvironment::Sandbox,
            )
        };

        let page = get(&machine, &format!("/?k={SESSION_KEY}"), ORIGIN);
        let duplicates = api(
            &machine,
            "/api/duplicates",
            r#"{"metadata": {"institution": {"institution_id": null}}}"#,
        );

        assert!(!page.body.contains("access-secret-xyz"));
        assert!(!duplicates.body.contains("access-secret-xyz"));
    }
}

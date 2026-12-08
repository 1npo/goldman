//! The emails goldman renders are the ones the Python build rendered:
//! `scripts/email-snapshot.py` renders `fixtures/email/scenario.json` with the Python
//! renderer into `expected.json`.

mod support;

use goldman::domain::alerts::{Alert, ChargeAlert, ThresholdAlert};
use goldman::domain::notify::Notification;
use goldman::domain::reports::{
    BudgetLine, CategoryLine, MerchantLine, REPORT_KINDS, ReportData, TransactionLine,
};
use goldman::domain::{Budget, Category, ItemStatus, Money, Period, PeriodKind, Transaction};
use goldman::services::email::{render_alert, render_item_status, render_report};
use jiff::civil::{Date, Weekday};
use serde_json::Value;
use support::*;

fn text(v: &Value) -> String {
    v.as_str().unwrap().to_owned()
}

fn money(v: &Value) -> Money {
    Money::usd(v.as_i64().unwrap())
}

fn count(v: &Value) -> u64 {
    v.as_u64().unwrap()
}

fn date(v: &Value) -> Date {
    text(v).parse().unwrap()
}

fn list(v: &Value) -> &[Value] {
    v.as_array().unwrap()
}

fn kind(v: &Value) -> PeriodKind {
    match text(v).as_str() {
        "day" => PeriodKind::Day,
        "week" => PeriodKind::Week,
        "month" => PeriodKind::Month,
        "quarter" => PeriodKind::Quarter,
        _ => PeriodKind::Year,
    }
}

fn period(kind: PeriodKind, day: &Value) -> Period {
    Period::containing(kind, date(day), Weekday::Monday)
}

fn report(r: &Value) -> ReportData {
    let name = REPORT_KINDS
        .iter()
        .map(|(name, _)| *name)
        .find(|name| *name == text(&r["name"]))
        .unwrap();
    ReportData {
        name,
        period: period(kind(&r["kind"]), &r["day"]),
        money_in: money(&r["money_in"]),
        money_out: money(&r["money_out"]),
        spend: money(&r["spend"]),
        previous_spend: money(&r["previous_spend"]),
        categories: list(&r["categories"])
            .iter()
            .map(|c| CategoryLine {
                name: text(&c["name"]),
                spend: money(&c["spend"]),
                count: count(&c["count"]),
                budget: c["budget"].as_object().map(|_| BudgetLine {
                    cap: money(&c["budget"]["cap"]),
                    spent: money(&c["budget"]["spent"]),
                    remaining: money(&c["budget"]["remaining"]),
                    fraction: c["budget"]["fraction"].as_f64().unwrap(),
                }),
            })
            .collect(),
        merchants: list(&r["merchants"])
            .iter()
            .map(|m| MerchantLine {
                name: text(&m["name"]),
                spend: money(&m["spend"]),
                count: count(&m["count"]),
            })
            .collect(),
        largest: list(&r["largest"])
            .iter()
            .map(|t| TransactionLine {
                date: date(&t["date"]),
                name: text(&t["name"]),
                account: text(&t["account"]),
                category: text(&t["category"]),
                spend: money(&t["spend"]),
            })
            .collect(),
        budget_period: (!r["budget_month"].is_null())
            .then(|| period(PeriodKind::Month, &r["budget_month"])),
        review_count: usize::try_from(count(&r["review_count"])).unwrap(),
        attention: list(&r["attention"]).iter().map(text).collect(),
    }
}

fn transaction(t: &Value) -> Transaction {
    let mut transaction = txn("txn-9", &text(&t["spend"]), day(2026, 11, 20));
    transaction.pending = t["pending"].as_bool().unwrap();
    transaction.merchant_name = t["merchant"].as_str().map(str::to_owned);
    transaction
}

fn category(name: &str) -> Category {
    Category {
        id: 3,
        ..Category::new(name)
    }
}

fn threshold(a: &Value) -> Alert {
    let kind = kind(&a["kind"]);
    Alert::Threshold(ThresholdAlert {
        category: category(&text(&a["category"])),
        budget: Budget {
            id: 1,
            category_id: 3,
            period_kind: kind,
            cap: Some(money(&a["cap"])),
            effective_from: day(2026, 1, 1),
            thresholds: None,
        },
        period: period(kind, &a["day"]),
        spent: money(&a["spent"]),
        crossed: list(&a["crossed"])
            .iter()
            .map(|t| t.as_f64().unwrap())
            .collect(),
        transaction: a["transaction"]
            .as_object()
            .map(|_| transaction(&a["transaction"])),
    })
}

fn charge(a: &Value) -> Alert {
    Alert::Charge(ChargeAlert {
        transaction: transaction(a),
        account_name: text(&a["account"]),
        category: a["category"].as_str().map(category),
        limit: money(&a["limit"]),
    })
}

fn item_status(s: &Value) -> Notification {
    let status = if text(&s["status"]) == "login_required" {
        ItemStatus::LoginRequired
    } else {
        ItemStatus::PendingDisconnect
    };
    render_item_status(
        &text(&s["label"]),
        &text(&s["item_id"]),
        status,
        s["error_code"].as_str(),
        date(&s["day"]),
    )
    .unwrap()
}

#[test]
fn every_email_matches_the_python_renderer() {
    let scenario: Value =
        serde_json::from_str(include_str!("fixtures/email/scenario.json")).unwrap();
    let expected: Value =
        serde_json::from_str(include_str!("fixtures/email/expected.json")).unwrap();

    let rendered: Vec<Notification> = list(&scenario["reports"])
        .iter()
        .map(|r| render_report(&report(r)))
        .chain(
            list(&scenario["thresholds"])
                .iter()
                .map(|a| render_alert(&threshold(a))),
        )
        .chain(
            list(&scenario["charges"])
                .iter()
                .map(|a| render_alert(&charge(a))),
        )
        .chain(list(&scenario["item_statuses"]).iter().map(item_status))
        .collect();

    assert_eq!(rendered.len(), list(&expected).len());
    for (got, want) in rendered.iter().zip(list(&expected)) {
        assert_eq!(got.subject, text(&want["subject"]));
        assert_eq!(got.text, text(&want["text"]), "{}", got.subject);
        assert_eq!(got.html, text(&want["html"]), "{}", got.subject);
    }
}

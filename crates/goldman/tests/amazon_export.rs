//! Reading the "Your Orders" zip.

#[path = "support/amazon.rs"]
mod amazon;

use std::path::Path;

use amazon::{DIGITAL, ORDERS, REFUNDS, Row, csv, digital, order, refund};
use goldman::Error;
use goldman::domain::orders::OrderExport;
use goldman::domain::{Currency, Money};
use goldman::services::amazon::read_export;
use jiff::civil::date;

fn read(orders: &[Row], refunds: &[Row]) -> OrderExport {
    let dir = tempfile::tempdir().unwrap();
    read_export(&amazon::export(dir.path(), orders, refunds)).unwrap()
}

fn read_digital(rows: &[Row]) -> OrderExport {
    let dir = tempfile::tempdir().unwrap();
    let header = digital("", "", &[])[0].clone();
    let path = amazon::zip(
        dir.path(),
        &[
            (ORDERS, &csv(&order(&[]), &[])),
            (REFUNDS, &csv(&refund(&[]), &[])),
            (DIGITAL, &csv(&header, rows)),
        ],
    );
    read_export(&path).unwrap()
}

fn refused(path: &Path) -> String {
    match read_export(path) {
        Err(Error::ExportFormat(message)) => message,
        other => panic!("expected a format error, got {other:?}"),
    }
}

fn skipped(export: &OrderExport) -> Vec<(&str, usize)> {
    export.skipped.iter().map(|(k, v)| (*k, *v)).collect()
}

#[test]
fn reads_a_shipped_line_with_every_field() {
    let export = read(&[order(&[])], &[]);

    let [line] = &export.lines[..] else {
        panic!("{export:?}")
    };
    assert_eq!(line.order_id, "111-0000001-0000001");
    assert_eq!(line.asin, "B000TEST01");
    assert_eq!(line.product_name, "Test Widget");
    assert_eq!(line.order_date, date(2026, 11, 10));
    assert_eq!(line.ship_date, Some(date(2026, 11, 11)));
    assert_eq!(line.total, Money::usd(1000));
    assert_eq!(line.card_last4.as_deref(), Some("1111"));
    assert_eq!(line.raw["Payment Method Type"], "Visa - 1111");
    assert!(!line.raw.contains_key("Shipping Address"));
    assert_eq!(export.rows_read, 1);
    assert!(export.skipped.is_empty());
}

#[test]
fn reads_dates_amounts_and_payment_methods_as_amazon_writes_them() {
    let export = read(
        &[
            order(&[("Ship Date", "2026-11-11T09:00:00Z and 2026-11-13T10:00:00Z")]),
            order(&[("Ship Date", "Not Available"), ("Total Amount", "'-0.65'")]),
            order(&[("Payment Method Type", ""), ("Total Amount", "$1,234.565")]),
            order(&[
                ("Payment Method Type", "Gift Certificate/Card"),
                ("Total Amount", "0.125"),
            ]),
            order(&[("Currency", "GBP"), ("Total Amount", "12.5")]),
            order(&[("Currency", ""), ("Total Amount", ".5")]),
        ],
        &[],
    );

    let cents: Vec<i64> = export.lines.iter().map(|l| l.total.cents()).collect();
    assert_eq!(cents, [1000, -65, 123_456, 12, 1250, 50]);
    assert_eq!(export.lines[0].ship_date, Some(date(2026, 11, 11)));
    assert_eq!(export.lines[1].ship_date, None);
    assert_eq!(export.lines[2].card_last4, None);
    assert_eq!(export.lines[3].card_last4, None);
    assert_eq!(
        export.lines[4].total.currency(),
        Currency::new("GBP").unwrap()
    );
    assert_eq!(export.lines[5].total.currency(), Currency::USD);
}

#[test]
fn rows_it_cannot_use_are_counted_by_reason() {
    let export = read(
        &[
            order(&[("Order Status", "Cancelled")]),
            order(&[("Total Amount", "Not Available")]),
            order(&[("Total Amount", "NaN")]),
            order(&[("Order Date", "yesterday")]),
            order(&[("Order ID", "")]),
            order(&[("Currency", "pounds")]),
            order(&[]),
        ],
        &[refund(&[("Refund Amount", "n/a")])],
    );

    assert_eq!(export.lines.len(), 1);
    assert!(export.refunds.is_empty());
    assert_eq!(export.rows_read, 8);
    assert_eq!(
        skipped(&export),
        [
            ("cancelled order", 1),
            ("no order id or date", 2),
            ("no total amount", 2),
            ("unreadable currency", 1),
            ("unreadable refund", 1),
        ]
    );
}

#[test]
fn reads_refunds_as_money_back() {
    let export = read(&[], &[refund(&[("Refund Amount", "-4.25")])]);

    let [one] = &export.refunds[..] else {
        panic!("{export:?}")
    };
    assert_eq!(one.order_id, "111-0000001-0000001");
    assert_eq!(one.amount, Money::usd(425));
    assert_eq!(one.date, date(2026, 11, 20));
}

#[test]
fn a_digital_item_is_one_line_summing_its_price_and_tax_rows() {
    let export = read_digital(&digital("4.99", "0.40", &[]));

    let [line] = &export.lines[..] else {
        panic!("{export:?}")
    };
    assert_eq!(line.order_id, "D01-0000001-0000001");
    assert_eq!(line.total, Money::usd(539));
    assert_eq!(line.ship_date, Some(line.order_date));
    assert_eq!(line.card_last4, None);
    assert_eq!(line.raw["Digital"], "yes");
    assert_eq!(line.raw["Total Amount"], "5.39");
    assert!(!line.raw.contains_key("Billing Address"));
    assert_eq!(export.rows_read, 2);
}

#[test]
fn digital_items_that_are_free_or_did_not_complete_are_counted() {
    let rows: Vec<Row> = [
        digital("0.0", "0.0", &[]),
        digital(
            "1",
            "0",
            &[
                ("Digital Order Item ID", "item-2"),
                ("Order Status", "FAILED"),
            ],
        ),
        digital("x", "0", &[("Digital Order Item ID", "item-3")]),
        digital("2.00", "0", &[("Digital Order Item ID", "item-4")]),
    ]
    .concat();

    let export = read_digital(&rows);

    assert_eq!(export.lines.len(), 1);
    assert_eq!(
        skipped(&export),
        [
            ("digital order not completed", 1),
            ("free digital item", 1),
            ("unreadable digital amount", 1),
        ]
    );
}

#[test]
fn reads_files_under_an_extra_top_level_folder() {
    let dir = tempfile::tempdir().unwrap();
    let path = amazon::zip(
        dir.path(),
        &[
            (
                &format!("Export/{ORDERS}"),
                &csv(&order(&[]), &[order(&[])]),
            ),
            (&format!("Export/{REFUNDS}"), &csv(&refund(&[]), &[])),
        ],
    );

    assert_eq!(read_export(&path).unwrap().lines.len(), 1);
}

#[test]
fn says_which_file_or_column_is_missing() {
    let dir = tempfile::tempdir().unwrap();
    let no_orders = amazon::zip(dir.path(), &[("readme.txt", "nothing here")]);
    assert_eq!(
        refused(&no_orders),
        "The export has no \"Your Amazon Orders/Order History.csv\"; \
         is it a \"Your Orders\" zip?"
    );

    let no_refunds = amazon::zip(dir.path(), &[(ORDERS, &csv(&order(&[]), &[]))]);
    assert!(refused(&no_refunds).contains("Refund Details.csv"));

    let mut header = order(&[]);
    header.retain(|(c, _)| !["Total Amount", "ASIN"].contains(c));
    let changed = amazon::zip(dir.path(), &[(ORDERS, &csv(&header, &[]))]);
    assert_eq!(
        refused(&changed),
        "\"Your Amazon Orders/Order History.csv\" has no column 'ASIN', 'Total Amount'; \
         Amazon may have changed the export format"
    );
}

#[test]
fn refuses_a_file_that_is_missing_or_not_a_zip() {
    let dir = tempfile::tempdir().unwrap();
    let text = dir.path().join("not.zip");
    std::fs::write(&text, "plain text").unwrap();

    assert!(refused(&text).contains("is not a readable zip file"));
    assert!(refused(&dir.path().join("nope.zip")).starts_with("No such file: "));
}

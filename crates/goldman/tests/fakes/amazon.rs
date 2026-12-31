//! Synthetic "Your Orders" zips. Every name and address is invented.

#![allow(dead_code)]

use std::io::{Cursor, Write};

use zip::ZipWriter;
use zip::write::SimpleFileOptions;

pub const ORDERS: &str = "Your Amazon Orders/Order History.csv";
pub const REFUNDS: &str = "Your Returns & Refunds/Refund Details.csv";
pub const DIGITAL: &str = "Your Amazon Orders/Digital Content Orders.csv";

/// What a client sends to import these orders and refunds: [`export_bytes`], read.
pub fn export_json(orders: &[Row], refunds: &[Row]) -> Vec<u8> {
    let zip = Cursor::new(export_bytes(orders, refunds));
    let export = goldman::services::amazon::read_export_from(zip, "orders.zip").unwrap();
    serde_json::to_vec(&export).unwrap()
}

/// A zip holding `members`, in memory.
pub fn zip_bytes(members: &[(&str, &str)]) -> Vec<u8> {
    let mut archive = ZipWriter::new(Cursor::new(Vec::new()));
    for (name, content) in members {
        archive
            .start_file(*name, SimpleFileOptions::default())
            .unwrap();
        archive.write_all(content.as_bytes()).unwrap();
    }
    archive.finish().unwrap().into_inner()
}

/// One row's cells by column.
pub type Row = Vec<(&'static str, &'static str)>;

fn with(mut row: Row, changes: &[(&'static str, &'static str)]) -> Row {
    for &(column, value) in changes {
        match row.iter_mut().find(|(c, _)| *c == column) {
            Some(cell) => cell.1 = value,
            None => row.push((column, value)),
        }
    }
    row
}

/// A shipped $10.00 item paid with a Visa ending 1111.
pub fn order(changes: &[(&'static str, &'static str)]) -> Row {
    let row = vec![
        ("Website", "Amazon.com"),
        ("Order ID", "111-0000001-0000001"),
        ("Order Date", "2026-11-10T08:00:00Z"),
        ("Currency", "USD"),
        ("ASIN", "B000TEST01"),
        ("Order Status", "Closed"),
        ("Ship Date", "2026-11-11T09:00:00Z"),
        ("Shipping Address", "1 Example Street, Nowhere"),
        ("Product Name", "Test Widget"),
        ("Total Amount", "10.00"),
        ("Payment Method Type", "Visa - 1111"),
    ];
    with(row, changes)
}

pub fn refund(changes: &[(&'static str, &'static str)]) -> Row {
    let row = vec![
        ("Order ID", "111-0000001-0000001"),
        ("Refund Amount", "10.00"),
        ("Refund Date", "2026-11-20T10:00:00Z"),
        ("Currency", "USD"),
    ];
    with(row, changes)
}

/// The two rows Amazon writes for one digital item.
pub fn digital(
    price: &'static str,
    tax: &'static str,
    changes: &[(&'static str, &'static str)],
) -> [Row; 2] {
    let row = vec![
        ("ASIN", "B000DIGI01"),
        ("Base Currency Code", "USD"),
        ("Billing Address", "1 Example Street, Nowhere"),
        ("Digital Order Item ID", "item-1"),
        ("Order Date", "2026-11-05T12:00:00Z"),
        ("Order ID", "D01-0000001-0000001"),
        ("Order Status", "SUCCESS"),
        ("Product Name", "Test Ebook"),
        ("Transaction Amount", ""),
    ];
    let row = with(row, changes);
    [
        with(row.clone(), &[("Transaction Amount", tax)]),
        with(row, &[("Transaction Amount", price)]),
    ]
}

/// A CSV with the columns of `header_from`, and the byte-order mark Amazon writes.
pub fn csv(header_from: &Row, rows: &[Row]) -> String {
    let quoted = |cell: &str| format!("\"{}\"", cell.replace('"', "\"\""));
    let columns: Vec<&str> = header_from.iter().map(|(c, _)| *c).collect();
    let mut text = format!(
        "\u{feff}{}\n",
        columns
            .iter()
            .map(|c| quoted(c))
            .collect::<Vec<_>>()
            .join(",")
    );
    for row in rows {
        let cells: Vec<String> = columns
            .iter()
            .map(|column| {
                let cell = row.iter().find(|(c, _)| c == column);
                quoted(cell.map_or("", |(_, v)| v))
            })
            .collect();
        text.push_str(&cells.join(","));
        text.push('\n');
    }
    text
}

/// A zip with these orders and refunds, in memory.
pub fn export_bytes(orders: &[Row], refunds: &[Row]) -> Vec<u8> {
    zip_bytes(&[
        (ORDERS, &csv(&order(&[]), orders)),
        (REFUNDS, &csv(&refund(&[]), refunds)),
        ("Delivery Photos/photo.jpg", "not really a photo"),
    ])
}

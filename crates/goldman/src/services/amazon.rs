//! Reading an Amazon "Your Orders" export (a zip) without extracting it.
//!
//! The export is mostly delivery photos, so only the CSVs goldman needs are streamed
//! out of the zip, and nothing is written to disk:
//!
//! - `Your Amazon Orders/Order History.csv`: one row per order line.
//! - `Your Returns & Refunds/Refund Details.csv`: one row per refund.
//! - `Your Amazon Orders/Digital Content Orders.csv` (optional): two rows per digital
//!   item (price and tax); the charge is the sum of their `Transaction Amount`.
//!
//! Rows that can't be used are counted by reason, never printed.

use std::collections::{BTreeMap, HashMap};
use std::fs::File;
use std::io::{BufReader, Read, Seek};
use std::path::Path;

use csv::StringRecord;
use jiff::civil::Date;
use zip::ZipArchive;

use crate::domain::orders::{OrderExport, OrderLine, Refund};
use crate::domain::{Currency, Money};
use crate::error::{Error, Result, quote};

const ORDERS_FILE: &str = "Your Amazon Orders/Order History.csv";
const REFUNDS_FILE: &str = "Your Returns & Refunds/Refund Details.csv";
const DIGITAL_FILE: &str = "Your Amazon Orders/Digital Content Orders.csv";

const ORDER_COLUMNS: [&str; 9] = [
    "Order ID",
    "Order Date",
    "Ship Date",
    "Order Status",
    "ASIN",
    "Product Name",
    "Total Amount",
    "Payment Method Type",
    "Currency",
];
/// Kept in a line's `raw_json` besides [`ORDER_COLUMNS`]; no names or addresses.
const EXTRA_COLUMNS: [&str; 8] = [
    "Shipment Status",
    "Original Quantity",
    "Unit Price",
    "Shipment Item Subtotal",
    "Shipment Item Subtotal Tax",
    "Shipping Charge",
    "Total Discounts",
    "Website",
];
const REFUND_COLUMNS: [&str; 4] = ["Order ID", "Refund Amount", "Refund Date", "Currency"];
const DIGITAL_COLUMNS: [&str; 8] = [
    "Order ID",
    "Digital Order Item ID",
    "Order Date",
    "Order Status",
    "ASIN",
    "Product Name",
    "Transaction Amount",
    "Base Currency Code",
];
/// Kept in a digital item's `raw_json`.
const DIGITAL_KEPT: [&str; 5] = [
    "Order ID",
    "Order Date",
    "Order Status",
    "ASIN",
    "Product Name",
];

fn format_error(message: String) -> Error {
    Error::ExportFormat(message)
}

/// One CSV's rows, read by column name.
struct Table {
    columns: HashMap<String, usize>,
    rows: Vec<StringRecord>,
}

impl Table {
    /// The text in `column`, or empty where the row or the file lacks it.
    fn get<'a>(&self, row: &'a StringRecord, column: &str) -> &'a str {
        self.columns
            .get(column)
            .and_then(|i| row.get(*i))
            .unwrap_or_default()
    }

    fn kept<'a>(
        &self,
        row: &StringRecord,
        columns: impl IntoIterator<Item = &'a str>,
    ) -> BTreeMap<String, String> {
        columns
            .into_iter()
            .map(|c| (c.to_owned(), self.get(row, c).trim().to_owned()))
            .collect()
    }
}

/// The member `name`, at the top level or under one folder.
fn find<R: Read + Seek>(archive: &ZipArchive<R>, name: &str) -> Option<String> {
    let nested = format!("/{name}");
    let names: Vec<_> = archive
        .file_names()
        .filter_map(std::result::Result::ok)
        .collect();
    names
        .iter()
        .find(|n| *n == name)
        .or_else(|| names.iter().find(|n| n.ends_with(&nested)))
        .map(ToString::to_string)
}

fn table<R: Read + Seek>(
    archive: &mut ZipArchive<R>,
    name: &str,
    required: &[&str],
) -> Result<Table> {
    let member = find(archive, name).ok_or_else(|| {
        format_error(format!(
            "The export has no \"{name}\"; is it a \"Your Orders\" zip?"
        ))
    })?;
    let unreadable = |e: String| format_error(format!("\"{name}\" can't be read: {e}"));
    let file = archive
        .by_name(&member)
        .map_err(|e| unreadable(e.to_string()))?;
    let mut reader = csv::ReaderBuilder::new().flexible(true).from_reader(file);
    let columns: HashMap<String, usize> = reader
        .headers()
        .map_err(|e| unreadable(e.to_string()))?
        .iter()
        .enumerate()
        // Amazon starts each file with a byte-order mark.
        .map(|(i, header)| (header.trim_start_matches('\u{feff}').to_owned(), i))
        .collect();
    let missing: Vec<String> = required
        .iter()
        .filter(|c| !columns.contains_key(**c))
        .map(|c| quote(c))
        .collect();
    if !missing.is_empty() {
        return Err(format_error(format!(
            "\"{name}\" has no column {}; Amazon may have changed the export format",
            missing.join(", ")
        )));
    }
    let rows = reader
        .records()
        .collect::<Result<_, _>>()
        .map_err(|e| unreadable(e.to_string()))?;
    Ok(Table { columns, rows })
}

/// Without surrounding whitespace and the stray quotes Amazon puts around some values.
fn clean(value: &str) -> &str {
    value.trim().trim_matches(['\'', '"']).trim()
}

/// An amount in cents, rounded half to even; None for anything that isn't one.
fn amount(text: &str, currency: Currency) -> Option<Money> {
    let text = clean(text).replace(',', "");
    let text = text.trim_start_matches('$');
    let (negative, digits) = match text.strip_prefix(['-', '+']) {
        Some(rest) => (text.starts_with('-'), rest),
        None => (false, text),
    };
    let (whole, fraction) = digits.split_once('.').unwrap_or((digits, ""));
    let all_digits = |s: &str| s.bytes().all(|b| b.is_ascii_digit());
    if (whole.is_empty() && fraction.is_empty()) || !all_digits(whole) || !all_digits(fraction) {
        return None;
    }
    let whole: i64 = if whole.is_empty() {
        0
    } else {
        whole.parse().ok()?
    };
    let mut places = fraction.bytes().map(|b| i64::from(b - b'0')).chain([0, 0]);
    let mut cents = whole
        .checked_mul(100)?
        .checked_add(places.next()? * 10 + places.next()?)?;
    let rest = fraction.get(2..).unwrap_or_default();
    if let Some(first) = rest.bytes().next() {
        let beyond_half = rest.bytes().skip(1).any(|b| b != b'0');
        if first > b'5' || (first == b'5' && (beyond_half || cents % 2 == 1)) {
            cents = cents.checked_add(1)?;
        }
    }
    Some(Money::new(if negative { -cents } else { cents }, currency))
}

/// The calendar day of an ISO date or timestamp. Where Amazon joined two timestamps
/// with " and " (a shipment sent in parts), the first wins.
fn day(text: &str) -> Option<Date> {
    let first = clean(text.split(" and ").next().unwrap_or_default());
    first.get(..10)?.parse().ok()
}

/// A blank currency is dollars.
fn currency(text: &str) -> Option<Currency> {
    let code = clean(text).to_uppercase();
    if code.is_empty() {
        return Some(Currency::USD);
    }
    Currency::new(&code).ok()
}

/// The four digits a payment method ends with.
fn last_four(method: &str) -> Option<String> {
    let method = clean(method).trim_end();
    let last = method.get(method.len().checked_sub(4)?..)?;
    last.bytes()
        .all(|b| b.is_ascii_digit())
        .then(|| last.to_owned())
}

fn skip(export: &mut OrderExport, reason: &'static str) {
    *export.skipped.entry(reason.to_owned()).or_default() += 1;
}

fn order_lines(table: &Table, export: &mut OrderExport) {
    for row in &table.rows {
        export.rows_read += 1;
        if clean(table.get(row, "Order Status")).eq_ignore_ascii_case("cancelled") {
            skip(export, "cancelled order");
            continue;
        }
        let Some(currency) = currency(table.get(row, "Currency")) else {
            skip(export, "unreadable currency");
            continue;
        };
        let Some(total) = amount(table.get(row, "Total Amount"), currency) else {
            skip(export, "no total amount");
            continue;
        };
        let order_id = clean(table.get(row, "Order ID"));
        let order_date = day(table.get(row, "Order Date")).filter(|_| !order_id.is_empty());
        let Some(order_date) = order_date else {
            skip(export, "no order id or date");
            continue;
        };
        export.lines.push(OrderLine {
            order_id: order_id.to_owned(),
            asin: clean(table.get(row, "ASIN")).to_owned(),
            n: 0,
            product_name: table.get(row, "Product Name").trim().to_owned(),
            order_date,
            ship_date: day(table.get(row, "Ship Date")),
            total,
            card_last4: last_four(table.get(row, "Payment Method Type")),
            raw: table.kept(row, ORDER_COLUMNS.into_iter().chain(EXTRA_COLUMNS)),
        });
    }
}

/// Cents as the shortest decimal: `5`, `5.4`, `5.39`.
fn shortest_decimal(money: Money) -> String {
    let text = money.decimal();
    text.trim_end_matches('0').trim_end_matches('.').to_owned()
}

/// One line per digital item: Amazon writes a `Price Amount` row and a `Tax` row, so
/// an item's rows are summed. The export names no card for these.
fn digital_lines(table: &Table, export: &mut OrderExport) {
    let mut order = Vec::new();
    let mut items: HashMap<&str, Vec<&StringRecord>> = HashMap::new();
    for row in &table.rows {
        export.rows_read += 1;
        let id = clean(table.get(row, "Digital Order Item ID"));
        let rows = items.entry(id).or_default();
        if rows.is_empty() {
            order.push(id);
        }
        rows.push(row);
    }
    for id in order {
        let rows = &items[id];
        let first = rows[0];
        if !clean(table.get(first, "Order Status")).eq_ignore_ascii_case("success") {
            skip(export, "digital order not completed");
            continue;
        }
        let total = currency(table.get(first, "Base Currency Code")).and_then(|currency| {
            rows.iter()
                .map(|row| amount(table.get(row, "Transaction Amount"), currency))
                .try_fold(Money::zero(currency), |sum, a| Some(sum + a?))
        });
        let Some(total) = total else {
            skip(export, "unreadable digital amount");
            continue;
        };
        let order_id = clean(table.get(first, "Order ID"));
        let order_date = day(table.get(first, "Order Date")).filter(|_| !order_id.is_empty());
        let Some(order_date) = order_date else {
            skip(export, "no order id or date");
            continue;
        };
        if total.cents() <= 0 {
            skip(export, "free digital item");
            continue;
        }
        let mut raw = table.kept(first, DIGITAL_KEPT);
        raw.insert("Total Amount".to_owned(), shortest_decimal(total));
        raw.insert("Digital".to_owned(), "yes".to_owned());
        export.lines.push(OrderLine {
            order_id: order_id.to_owned(),
            asin: clean(table.get(first, "ASIN")).to_owned(),
            n: 0,
            product_name: table.get(first, "Product Name").trim().to_owned(),
            order_date,
            ship_date: Some(order_date),
            total,
            card_last4: None,
            raw,
        });
    }
}

fn refunds(table: &Table, export: &mut OrderExport) {
    for row in &table.rows {
        export.rows_read += 1;
        let order_id = clean(table.get(row, "Order ID"));
        let money = currency(table.get(row, "Currency"))
            .and_then(|currency| amount(table.get(row, "Refund Amount"), currency));
        match (money, day(table.get(row, "Refund Date"))) {
            (Some(money), Some(date)) if !order_id.is_empty() => export.refunds.push(Refund {
                order_id: order_id.to_owned(),
                n: 0,
                amount: if money.cents() < 0 { -money } else { money },
                date,
                product: None,
            }),
            _ => skip(export, "unreadable refund"),
        }
    }
}

/// Reads the export zip at `path`. [`Error::ExportFormat`] when it isn't a zip, lacks
/// one of the two main CSVs, or a CSV lacks a column goldman needs.
pub fn read_export(path: &Path) -> Result<OrderExport> {
    let file = File::open(path).map_err(|e| {
        format_error(if e.kind() == std::io::ErrorKind::NotFound {
            format!("No such file: {}", path.display())
        } else {
            format!("{} is not a readable zip file: {e}", path.display())
        })
    })?;
    read_export_from(BufReader::new(file), &path.display().to_string())
}

/// Reads the export zip from `reader`; `name` is what messages call it (a path, or
/// "Your Orders.zip"). Errors are as for [`read_export`].
pub fn read_export_from(reader: impl Read + Seek, name: &str) -> Result<OrderExport> {
    let mut archive = ZipArchive::new(reader)
        .map_err(|e| format_error(format!("{name} is not a readable zip file: {e}")))?;
    let mut export = OrderExport::default();
    order_lines(
        &table(&mut archive, ORDERS_FILE, &ORDER_COLUMNS)?,
        &mut export,
    );
    if find(&archive, DIGITAL_FILE).is_some() {
        digital_lines(
            &table(&mut archive, DIGITAL_FILE, &DIGITAL_COLUMNS)?,
            &mut export,
        );
    }
    refunds(
        &table(&mut archive, REFUNDS_FILE, &REFUND_COLUMNS)?,
        &mut export,
    );
    export.number();
    Ok(export)
}

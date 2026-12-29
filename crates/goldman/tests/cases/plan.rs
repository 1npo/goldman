//! A month's plan, the income it expects, and refunds linked to purchases.

use crate::backends::backend_cases;
use crate::support::*;
use goldman::domain::alerts::{Alert, AlertSettings, evaluate_alerts};
use goldman::domain::categories::set_contribution;
use goldman::domain::insights::{cashflow, entries};
use goldman::domain::paydays::{PayEvery, Paydays};
use goldman::domain::plan::{MonthPlan, SourceKind, Standing, month_plan, upcoming_income};
use goldman::domain::refunds::{
    Likeness, link_refund, link_refunds, refund_candidates, unlink_refunds,
};
use goldman::domain::reports::build_report;
use goldman::domain::{
    Budget, Category, Classification, ClassificationSource, LinkMethod, Money, Period, PeriodKind,
    RefundLink, TransactionCategory, TransactionLink,
};
use goldman::storage::{Database, Tx};
use jiff::civil::{Date, Weekday};

fn month(y: i16, m: i8) -> Period {
    Period::containing(PeriodKind::Month, day(y, m, 1), Weekday::Monday)
}

/// The day the plan is looked at.
fn today() -> Date {
    day(2026, 12, 26)
}

fn put(tx: &mut impl Tx, id: &str, spend: &str, on: Date, merchant: &str, tc: i64) {
    let mut t = txn(id, spend, on);
    t.merchant_name = Some(merchant.to_owned());
    tx.upsert_transaction(&t).unwrap();
    tx.insert_classification(&Classification::new(
        id,
        Some(tc),
        ClassificationSource::Manual,
        t0(),
    ))
    .unwrap();
}

fn cap(tx: &mut impl Tx, category: i64, cents: i64) {
    tx.insert_budget(&Budget {
        id: 0,
        category_id: category,
        period_kind: PeriodKind::Month,
        cap: Some(Money::usd(cents)),
        effective_from: day(2026, 1, 1),
        thresholds: None,
    })
    .unwrap();
}

/// The transaction categories of the seeded data.
struct Seeded {
    saving: i64,
    shopping: i64,
    income: i64,
    transfers: i64,
}

/// Paychecks of $3,000 every other Wednesday (one posted a day late), for a payday on
/// the Friday after it, which is the default; other income, near
/// $300 on the 10th; and budgets: shopping $500, housing $2,000, contributions $1,000.
/// December so far: $100 of shopping, $2,000 of rent, and $1,200 contributed.
fn seed(tx: &mut impl Tx) -> Seeded {
    seed_account(tx);
    let (shopping, shopping_tc) = seed_category(tx, "shopping");
    let (housing, housing_tc) = seed_category(tx, "housing");
    let (saving, saving_tc) = seed_category(tx, "saving");
    set_contribution(tx, "saving", true).unwrap();
    let outside = |tx: &mut _, name: &str| -> i64 {
        let c = Tx::insert_category(
            tx,
            &Category {
                counts_toward_spend: false,
                ..Category::new(name)
            },
        )
        .unwrap();
        Tx::insert_transaction_category(tx, &TransactionCategory::new(name, c.id))
            .unwrap()
            .id
    };
    let (income, transfers) = (outside(tx, "income"), outside(tx, "transfers"));
    for (i, on) in [
        day(2026, 10, 7),
        day(2026, 10, 22), // a day late
        day(2026, 11, 4),
        day(2026, 11, 18),
        day(2026, 12, 2),
        day(2026, 12, 16),
    ]
    .into_iter()
    .enumerate()
    {
        put(tx, &format!("pay{i}"), "-3000.00", on, "Employer", income);
    }
    for (m, spend) in [(10, "-290.00"), (11, "-300.00"), (12, "-310.00")] {
        put(
            tx,
            &format!("int{m}"),
            spend,
            day(2026, m, 10),
            "Interest",
            income,
        );
    }
    put(
        tx,
        "s1",
        "100.00",
        day(2026, 12, 5),
        "Bookshop",
        shopping_tc.id,
    );
    put(
        tx,
        "h1",
        "2000.00",
        day(2026, 12, 1),
        "Landlord",
        housing_tc.id,
    );
    put(tx, "c1", "1200.00", day(2026, 12, 3), "Vault", saving_tc.id);
    cap(tx, shopping.id, 50_000);
    cap(tx, housing.id, 200_000);
    cap(tx, saving.id, 100_000);
    Seeded {
        saving: saving_tc.id,
        shopping: shopping_tc.id,
        income,
        transfers,
    }
}

/// Money into savings that Plaid files under `pfc`.
fn into_savings(tx: &mut impl Tx, s: &Seeded, id: &str, spend: &str, on: Date, pfc: &str) {
    put(tx, id, spend, on, "Vault", s.saving);
    let mut t = tx.transaction(id).unwrap().unwrap();
    t.pfc_primary = Some(pfc.to_owned());
    tx.upsert_transaction(&t).unwrap();
}

/// The plan's paychecks: received and expected, in cents.
fn paychecks(plan: &MonthPlan) -> (i64, i64) {
    let source = plan.sources[0];
    assert_eq!(source.kind, SourceKind::Paychecks);
    (source.money.received.cents(), source.money.expected.cents())
}

fn plan(tx: &impl Tx) -> MonthPlan {
    month_plan(tx, month(2026, 12), today()).unwrap()
}

fn standing(plan: &MonthPlan, name: &str) -> Standing {
    plan.budgets
        .iter()
        .find(|l| l.status.category.name == name)
        .unwrap()
        .standing
}

fn spent(tx: &impl Tx, m: Period, name: &str) -> i64 {
    tx.budget_status(&m)
        .unwrap()
        .iter()
        .find(|s| s.category.name == name)
        .unwrap()
        .spent
        .cents()
}

/// The payments of `name`'s line in December's plan, budgeted or not.
fn payments(plan: &MonthPlan, name: &str) -> u64 {
    let budgeted = plan.budgets.iter().find(|l| l.status.category.name == name);
    budgeted.map_or_else(
        || {
            plan.unbudgeted
                .iter()
                .find(|c| c.name == name)
                .unwrap()
                .payments
        },
        |l| l.payments,
    )
}

/// Says that `detail` records what `settlement` paid for.
fn explains(tx: &mut impl Tx, settlement: &str, detail: &str) {
    tx.add_link(&TransactionLink {
        detail_id: detail.to_owned(),
        settlement_id: settlement.to_owned(),
        method: LinkMethod::Auto,
        created_at: t0(),
        confidence: None,
    })
    .unwrap();
}

fn refund_of(tx: &mut impl Tx, purchase: &str, refund: &str) {
    tx.add_refund_link(&RefundLink {
        refund_id: refund.to_owned(),
        purchase_id: purchase.to_owned(),
        method: LinkMethod::Manual,
        created_at: t0(),
    })
    .unwrap();
}

backend_cases! {
    // --- The plan --------------------------------------------------------------------

    fn a_plan_adds_up_income_budgets_and_what_is_left(db) {
        let mut tx = db.begin().unwrap();
        seed(&mut tx);
        let p = plan(&tx);
        assert_eq!(p.income, Money::usd(631_000));
        // The next payday is 1 January, though its paycheck comes on 30 December.
        assert_eq!(p.upcoming, []);
        assert_eq!(p.expected_income, Money::usd(631_000));
        let sources: Vec<_> = p.sources.iter().map(|s| (s.kind, s.money.received.cents(), s.money.expected.cents())).collect();
        assert_eq!(sources, [(SourceKind::Paychecks, 600_000, 600_000), (SourceKind::Other, 31_000, 31_000)]);
        assert_eq!(p.allocated, Money::usd(350_000));
        assert_eq!(p.unallocated, Money::usd(281_000));
        assert_eq!((p.spent, p.spending_cap), (Money::usd(210_000), Money::usd(250_000)));
        assert_eq!((p.contributed, p.contribution_target), (Money::usd(120_000), Money::usd(100_000)));
        assert_eq!(p.left, Money::usd(301_000));
        assert!(p.unbudgeted.is_empty());
    }

    fn a_budget_is_over_only_past_its_cap_and_a_contribution_short_only_under_it(db) {
        let mut tx = db.begin().unwrap();
        let s = seed(&mut tx);
        assert_eq!(standing(&plan(&tx), "housing"), Standing::Ok, "exactly at the cap");
        assert_eq!(standing(&plan(&tx), "saving"), Standing::Met, "past the target");
        assert_eq!(standing(&plan(&tx), "shopping"), Standing::Ok);

        put(&mut tx, "s2", "300.00", day(2026, 12, 6), "Shop", s.shopping);
        assert_eq!(standing(&plan(&tx), "shopping"), Standing::Near);
        let later = month_plan(&tx, month(2026, 12), day(2027, 1, 20)).unwrap();
        assert_eq!(standing(&later, "shopping"), Standing::Ok, "a month that ended under its cap");

        put(&mut tx, "s3", "100.01", day(2026, 12, 7), "Shop", s.shopping);
        assert_eq!(standing(&plan(&tx), "shopping"), Standing::Over);

        let mut met = tx.transaction("c1").unwrap().unwrap();
        met.amount = Money::usd(-100_000);
        tx.upsert_transaction(&met).unwrap();
        assert_eq!(standing(&plan(&tx), "saving"), Standing::Met, "exactly at the target");
        met.amount = Money::usd(-99_999);
        tx.upsert_transaction(&met).unwrap();
        assert_eq!(standing(&plan(&tx), "saving"), Standing::Short);
    }

    fn spending_without_a_budget_is_listed_and_counted(db) {
        let mut tx = db.begin().unwrap();
        seed(&mut tx);
        let (_, travel) = seed_category(&mut tx, "travel");
        put(&mut tx, "t1", "40.00", day(2026, 12, 8), "Train", travel.id);
        tx.upsert_transaction(&txn("u1", "5.00", day(2026, 12, 9))).unwrap();
        let p = plan(&tx);
        let names: Vec<_> = p.unbudgeted.iter().map(|c| (c.name.as_str(), c.spend.cents())).collect();
        assert_eq!(names, [("travel", 4000), ("unclassified", 500)]);
        assert_eq!(p.spent, Money::usd(214_500));
    }

    fn a_contribution_category_must_count_toward_spending(db) {
        let mut tx = db.begin().unwrap();
        seed(&mut tx);
        assert!(set_contribution(&mut tx, "income", true).is_err());
        assert!(!set_contribution(&mut tx, "saving", false).unwrap().is_contribution);
    }

    fn a_contribution_never_sends_a_threshold_alert(db) {
        let mut tx = db.begin().unwrap();
        seed(&mut tx);
        tx.commit().unwrap();
        let settings = AlertSettings {
            thresholds: vec![1.0],
            single_charge_over: Money::usd(10_000_000),
            category_limits: std::collections::BTreeMap::new(),
            week_start: Weekday::Monday,
        };
        let alerts = evaluate_alerts(&db, today(), &settings).unwrap();
        let names: Vec<_> = alerts
            .iter()
            .map(|a| match a {
                Alert::Threshold(t) => t.category.name.as_str(),
                Alert::Charge(_) => "a charge",
            })
            .collect();
        assert_eq!(names, ["housing"]);
    }

    // --- Payments ---------------------------------------------------------------------

    fn a_paypal_purchase_and_its_card_charge_are_one_payment(db) {
        let mut tx = db.begin().unwrap();
        let s = seed(&mut tx);
        put(&mut tx, "card", "30.00", day(2026, 12, 8), "PayPal", s.shopping);
        put(&mut tx, "paypal", "30.00", day(2026, 12, 8), "Bookshop", s.shopping);
        explains(&mut tx, "card", "paypal");
        // s1, and the purchase that stands for the charge.
        assert_eq!(payments(&plan(&tx), "shopping"), 2);
    }

    fn a_charge_for_three_items_is_one_payment_in_each_category_it_reaches(db) {
        let mut tx = db.begin().unwrap();
        let s = seed(&mut tx);
        let (_, travel) = seed_category(&mut tx, "travel");
        put(&mut tx, "card", "60.00", day(2026, 12, 8), "Amazon", s.shopping);
        for (id, category) in [("i1", s.shopping), ("i2", s.shopping), ("i3", travel.id)] {
            put(&mut tx, id, "20.00", day(2026, 12, 8), "Amazon", category);
            explains(&mut tx, "card", id);
        }
        let p = plan(&tx);
        assert_eq!(payments(&p, "shopping"), 2);
        assert_eq!(payments(&p, "travel"), 1);
    }

    fn a_refund_is_no_payment_whether_or_not_it_is_linked_to_its_purchase(db) {
        let mut tx = db.begin().unwrap();
        let s = seed(&mut tx);
        put(&mut tx, "r1", "-25.00", day(2026, 12, 8), "Bookshop", s.shopping);
        put(&mut tx, "r2", "-10.00", day(2026, 12, 9), "Bookshop", s.shopping);
        refund_of(&mut tx, "s1", "r2");
        let p = plan(&tx);
        assert_eq!(payments(&p, "shopping"), 1);
        assert_eq!(payments(&p, "housing"), 1);
    }

    fn interest_earned_is_no_payment_and_interest_charged_is_one(db) {
        let mut tx = db.begin().unwrap();
        let s = seed(&mut tx);
        into_savings(&mut tx, &s, "earned", "-4.00", day(2026, 12, 8), "INCOME");
        let (_, fees) = seed_category(&mut tx, "fees");
        put(&mut tx, "charged", "4.00", day(2026, 12, 8), "Card interest", fees.id);
        let p = plan(&tx);
        assert_eq!(payments(&p, "saving"), 1, "what went in, not what it earned");
        assert_eq!(payments(&p, "fees"), 1);
    }

    fn spending_with_no_category_counts_its_payments(db) {
        let mut tx = db.begin().unwrap();
        seed(&mut tx);
        for id in ["u1", "u2"] {
            tx.upsert_transaction(&txn(id, "5.00", day(2026, 12, 9))).unwrap();
        }
        assert_eq!(payments(&plan(&tx), "unclassified"), 2);
    }

    // --- Expected income -------------------------------------------------------------

    fn a_months_income_is_estimated_from_its_paydays_and_average_interest(db) {
        let mut tx = db.begin().unwrap();
        seed(&mut tx);
        let history = entries(&tx, day(2026, 9, 1), day(2026, 12, 27)).unwrap();
        let expected = |y, m| -> Vec<_> {
            upcoming_income(&history, &month(y, m), today())
                .into_iter()
                .map(|u| (u.date, u.amount.cents()))
                .collect()
        };
        assert_eq!(
            expected(2027, 1),
            [(day(2027, 1, 10), 30_000), (day(2027, 1, 13), 300_000), (day(2027, 1, 27), 300_000)]
        );
        let june: Vec<_> = expected(2027, 6).into_iter().filter(|(_, c)| *c == 300_000).collect();
        assert_eq!(june.len(), 3, "2, 16 and 30 June");
        assert_eq!(expected(2026, 11), [], "a month that is over");
    }

    fn a_changed_paycheck_is_what_the_next_ones_are_expected_to_be(db) {
        let mut tx = db.begin().unwrap();
        let s = seed(&mut tx);
        put(&mut tx, "raise", "-2900.00", day(2026, 12, 30), "Employer", s.income);
        let history = entries(&tx, day(2026, 9, 1), day(2027, 1, 3)).unwrap();
        let next = upcoming_income(&history, &month(2027, 1), day(2027, 1, 2));
        assert_eq!(next.iter().filter(|u| u.amount == Money::usd(290_000)).count(), 2);
    }

    fn irregular_income_and_income_that_stopped_are_not_expected(db) {
        let mut tx = db.begin().unwrap();
        let s = seed(&mut tx);
        put(&mut tx, "atm1", "-3.50", day(2026, 9, 10), "ATM", s.income);
        put(&mut tx, "atm2", "-3.50", day(2026, 12, 10), "ATM", s.income);
        let history = entries(&tx, day(2026, 9, 1), day(2026, 12, 27)).unwrap();
        let soon = upcoming_income(&history, &month(2027, 1), today());
        assert!(soon.iter().all(|u| u.name != "ATM"));
        let after = upcoming_income(&history, &month(2027, 2), day(2027, 2, 1));
        assert_eq!(after, [], "nothing came for a month");
    }

    // --- Paydays ---------------------------------------------------------------------

    fn a_paycheck_deposited_early_is_income_of_its_paydays_month(db) {
        let mut tx = db.begin().unwrap();
        let s = seed(&mut tx);
        put(&mut tx, "early", "-3000.00", day(2026, 12, 30), "Employer", s.income);
        let on = day(2026, 12, 31);

        assert_eq!(paychecks(&month_plan(&tx, month(2026, 12), on).unwrap()), (600_000, 600_000));
        let january = month_plan(&tx, month(2027, 1), on).unwrap();
        assert_eq!(paychecks(&january), (300_000, 900_000), "1, 15 and 29 January");
        let dates: Vec<_> = january.upcoming.iter().filter(|u| u.name == "Employer").map(|u| u.date).collect();
        assert_eq!(dates, [day(2027, 1, 15), day(2027, 1, 29)]);
    }

    fn without_early_deposits_a_paycheck_keeps_the_day_it_arrived(db) {
        let mut tx = db.begin().unwrap();
        let s = seed(&mut tx);
        Paydays { early_days: 0, ..Paydays::default() }.save(&mut tx).unwrap();
        put(&mut tx, "early", "-3000.00", day(2026, 12, 30), "Employer", s.income);
        let on = day(2026, 12, 31);
        assert_eq!(paychecks(&month_plan(&tx, month(2026, 12), on).unwrap()).0, 900_000);
        assert_eq!(paychecks(&month_plan(&tx, month(2027, 1), on).unwrap()).0, 0);
    }

    fn a_paycheck_deposited_after_the_month_counts_on_its_payday_too(db) {
        let mut tx = db.begin().unwrap();
        let s = seed(&mut tx);
        Paydays { every: PayEvery::TwoWeeks, day: day(2026, 12, 31), early_days: 2 }.save(&mut tx).unwrap();
        put(&mut tx, "late", "-3000.00", day(2027, 1, 2), "Employer", s.income);
        let on = day(2027, 1, 3);
        assert_eq!(paychecks(&month_plan(&tx, month(2026, 12), on).unwrap()).0, 900_000);
        assert_eq!(paychecks(&month_plan(&tx, month(2027, 1), on).unwrap()).0, 0);
    }

    fn income_that_does_not_come_on_the_paydays_keeps_its_own_days(db) {
        let mut tx = db.begin().unwrap();
        seed(&mut tx);
        for other in [
            Paydays { every: PayEvery::TwoWeeks, day: day(2027, 1, 8), early_days: 2 },
            Paydays { every: PayEvery::Month, day: day(2027, 1, 1), early_days: 2 },
        ] {
            other.save(&mut tx).unwrap();
            let p = plan(&tx);
            let dates: Vec<_> = p.upcoming.iter().map(|u| u.date).collect();
            assert_eq!(dates, [day(2026, 12, 30)], "{other:?}");
            assert_eq!(paychecks(&p), (600_000, 900_000), "{other:?}");
        }
    }

    fn monthly_pay_counts_on_its_payday(db) {
        let mut tx = db.begin().unwrap();
        seed_account(&mut tx);
        let (_, income) = seed_category(&mut tx, "income");
        for (i, on) in [day(2026, 9, 29), day(2026, 10, 30), day(2026, 11, 27), day(2026, 12, 30)].into_iter().enumerate() {
            put(&mut tx, &format!("pay{i}"), "-5000.00", on, "Employer", income.id);
        }
        Paydays { every: PayEvery::Month, day: day(2026, 1, 1), early_days: 2 }.save(&mut tx).unwrap();
        let on = day(2026, 12, 31);
        let got = |y, m| paychecks(&month_plan(&tx, month(y, m), on).unwrap());
        assert_eq!(got(2026, 12), (500_000, 500_000), "deposited on 27 November");
        assert_eq!(got(2027, 1), (500_000, 500_000), "deposited on 30 December");
        assert_eq!(got(2027, 2), (0, 500_000));
    }

    // --- Interest on contributions ---------------------------------------------------

    fn interest_adds_to_contributions_and_pays_for_part_of_the_target(db) {
        let mut tx = db.begin().unwrap();
        let s = seed(&mut tx);
        for m in [10, 11, 12] {
            into_savings(&mut tx, &s, &format!("i{m}"), "-50.00", day(2026, m, 9), "INCOME");
        }
        let p = plan(&tx);
        assert_eq!(p.contributed, Money::usd(125_000));
        assert_eq!((p.interest.received, p.interest.expected), (Money::usd(5_000), Money::usd(5_000)));
        assert_eq!(p.income, Money::usd(631_000), "not income");
        assert_eq!(p.unallocated, Money::usd(286_000));
        assert_eq!(p.left, Money::usd(301_000), "it came in and was put away");
        assert_eq!(spent(&tx, month(2026, 12), "saving"), 125_000);

        let january = month_plan(&tx, month(2027, 1), today()).unwrap();
        assert_eq!((january.interest.received, january.interest.expected), (Money::usd(0), Money::usd(5_000)));

        let history = entries(&tx, day(2026, 12, 1), day(2027, 1, 1)).unwrap();
        let flow = &cashflow(&history, &[month(2026, 12)])[0];
        assert_eq!(flow.spend, Money::usd(335_000));
        assert_eq!(flow.net(), p.left);
        let trend = tx.monthly_trend(1, today()).unwrap();
        assert_eq!(trend[0].spend, flow.spend);
    }

    fn money_taken_back_out_of_savings_reduces_contributions(db) {
        let mut tx = db.begin().unwrap();
        let s = seed(&mut tx);
        into_savings(&mut tx, &s, "out", "-200.00", day(2026, 12, 9), "TRANSFER_IN");
        into_savings(&mut tx, &s, "i1", "-50.00", day(2026, 12, 10), "INCOME");
        into_savings(&mut tx, &s, "i2", "10.00", day(2026, 12, 11), "INCOME"); // interest corrected
        let p = plan(&tx);
        assert_eq!(p.contributed, Money::usd(104_000));
        assert_eq!(p.interest.received, Money::usd(4_000));
        assert_eq!(spent(&tx, month(2026, 12), "saving"), 104_000);
    }

    // --- Refunds ---------------------------------------------------------------------

    fn a_linked_refund_puts_its_purchases_budget_back(db) {
        let mut tx = db.begin().unwrap();
        let s = seed(&mut tx);
        let december = month(2026, 12);
        assert_eq!(spent(&tx, december, "shopping"), 10_000);
        put(&mut tx, "buy", "15.00", day(2026, 12, 20), "Amazon", s.shopping);
        assert_eq!(spent(&tx, december, "shopping"), 11_500);

        // The money comes back next month, as income.
        put(&mut tx, "back", "-15.00", day(2027, 1, 4), "Amazon", s.income);
        assert_eq!(spent(&tx, december, "shopping"), 11_500);
        assert_eq!(month_plan(&tx, month(2027, 1), day(2027, 1, 5)).unwrap().income, Money::usd(1_500));

        link_refund(&mut tx, "back", "buy", t0()).unwrap();

        assert_eq!(spent(&tx, december, "shopping"), 10_000);
        assert_eq!(spent(&tx, month(2027, 1), "shopping"), 0);
        assert_eq!(month_plan(&tx, month(2027, 1), day(2027, 1, 5)).unwrap().income, Money::usd(0));
        let shopping = |r: goldman::domain::reports::ReportData| {
            r.categories.into_iter().find(|c| c.name == "shopping").unwrap().spend.cents()
        };
        assert_eq!(shopping(build_report(&tx, december).unwrap()), 10_000);
        let insight: i64 = entries(&tx, december.start(), december.end())
            .unwrap()
            .iter()
            .filter(|e| e.category_name() == "shopping")
            .map(goldman::domain::insights::Entry::spend_cents)
            .sum();
        assert_eq!(insight, 10_000);
        let trend = tx.monthly_trend(2, day(2027, 1, 5)).unwrap();
        assert_eq!(trend[0].spend, Money::usd(330_000));

        assert_eq!(unlink_refunds(&mut tx, "buy", t0()).unwrap(), 1);
        assert_eq!(spent(&tx, december, "shopping"), 11_500);
    }

    fn a_partial_refund_lowers_the_budget_by_its_amount(db) {
        let mut tx = db.begin().unwrap();
        let s = seed(&mut tx);
        put(&mut tx, "buy", "15.00", day(2026, 12, 20), "Amazon", s.shopping);
        put(&mut tx, "back", "-5.00", day(2026, 12, 22), "Amazon", s.income);
        link_refund(&mut tx, "back", "buy", t0()).unwrap();
        assert_eq!(spent(&tx, month(2026, 12), "shopping"), 11_000);
    }

    fn a_link_to_a_removed_purchase_does_nothing(db) {
        let mut tx = db.begin().unwrap();
        let s = seed(&mut tx);
        put(&mut tx, "buy", "15.00", day(2026, 12, 20), "Amazon", s.shopping);
        put(&mut tx, "back", "-15.00", day(2026, 12, 22), "Amazon", s.income);
        link_refund(&mut tx, "back", "buy", t0()).unwrap();
        tx.mark_removed("buy", t(1)).unwrap();
        assert_eq!(spent(&tx, month(2026, 12), "shopping"), 10_000);
        assert_eq!(plan(&tx).income, Money::usd(632_500));
    }

    fn only_a_posted_refund_and_purchase_link(db) {
        let mut tx = db.begin().unwrap();
        let s = seed(&mut tx);
        put(&mut tx, "back", "-15.00", day(2026, 12, 22), "Amazon", s.income);
        assert!(link_refund(&mut tx, "back", "pay1", t0()).is_err(), "not a purchase");
        assert!(link_refund(&mut tx, "s1", "h1", t0()).is_err(), "not a refund");
        assert!(link_refund(&mut tx, "back", "nope", t0()).is_err());
        let mut pending = txn("p1", "15.00", day(2026, 12, 21));
        pending.pending = true;
        tx.upsert_transaction(&pending).unwrap();
        assert!(link_refund(&mut tx, "back", "p1", t0()).is_err(), "pending");
    }

    fn a_refund_links_itself_to_the_only_purchase_it_can_be_for(db) {
        let mut tx = db.begin().unwrap();
        let s = seed(&mut tx);
        put(&mut tx, "buy", "26.55", day(2026, 11, 20), "Valve", s.shopping);
        put(&mut tx, "back", "-26.55", day(2026, 11, 23), "Valve", s.income);
        // Two alike: which one came back is the user's to say.
        put(&mut tx, "a1", "9.00", day(2026, 11, 1), "Cafe", s.shopping);
        put(&mut tx, "a2", "9.00", day(2026, 11, 2), "Cafe", s.shopping);
        put(&mut tx, "a-back", "-9.00", day(2026, 11, 3), "Cafe", s.income);
        // Not a refund, though the amounts match.
        put(&mut tx, "move-in", "-100.00", day(2026, 12, 6), "Bookshop", s.transfers);

        assert_eq!(link_refunds(&mut tx, t0()).unwrap(), 1);
        let links = tx.refund_links().unwrap();
        assert_eq!((links[0].refund_id.as_str(), links[0].purchase_id.as_str()), ("back", "buy"));
        assert_eq!(link_refunds(&mut tx, t0()).unwrap(), 0, "running again changes nothing");

        unlink_refunds(&mut tx, "back", t0()).unwrap();
        assert_eq!(link_refunds(&mut tx, t0()).unwrap(), 0, "an undone link stays undone");
        link_refund(&mut tx, "back", "buy", t0()).unwrap();
        assert_eq!(tx.refund_links().unwrap().len(), 1);
    }

    fn an_amazon_refund_links_to_the_line_of_its_own_order(db) {
        let mut tx = db.begin().unwrap();
        let s = seed(&mut tx);
        let order = |tx: &mut _, id: &str, spend: &str, on, number: &str, tc| {
            put(tx, id, spend, on, "Amazon", tc);
            let mut t = Tx::transaction(tx, id).unwrap().unwrap();
            t.raw_json = format!(r#"{{"Order ID": "{number}"}}"#);
            Tx::upsert_transaction(tx, &t).unwrap();
        };
        order(&mut tx, "l1", "20.00", day(2026, 11, 1), "A", s.shopping);
        order(&mut tx, "l2", "30.00", day(2026, 11, 1), "A", s.shopping);
        order(&mut tx, "l3", "20.00", day(2026, 11, 2), "B", s.shopping);
        order(&mut tx, "r1", "-20.00", day(2026, 11, 9), "A", s.income);
        order(&mut tx, "r2", "-12.00", day(2026, 11, 9), "A", s.income); // which line?
        order(&mut tx, "r3", "-8.00", day(2026, 11, 9), "B", s.income); // part of the only line

        link_refunds(&mut tx, t0()).unwrap();
        let links: Vec<_> = tx.refund_links().unwrap().into_iter().map(|l| (l.refund_id, l.purchase_id)).collect();
        let pair = |a: &str, b: &str| (a.to_owned(), b.to_owned());
        // After r1 took all of l1, only l2 can have had $12 back.
        assert_eq!(links, [pair("r1", "l1"), pair("r2", "l2"), pair("r3", "l3")]);
    }

    fn purchases_to_link_are_offered_likeliest_first(db) {
        let mut tx = db.begin().unwrap();
        let s = seed(&mut tx);
        put(&mut tx, "same", "15.00", day(2026, 11, 1), "Amazon", s.shopping);
        put(&mut tx, "shop", "40.00", day(2026, 12, 1), "Amazon", s.shopping);
        put(&mut tx, "sum", "15.00", day(2026, 12, 2), "Cafe", s.shopping);
        put(&mut tx, "after", "15.00", day(2026, 12, 30), "Amazon", s.shopping);
        put(&mut tx, "back", "-15.00", day(2026, 12, 22), "Amazon", s.income);
        let refund = tx.transaction("back").unwrap().unwrap();
        let found = refund_candidates(&tx, &refund, 3).unwrap();
        let ids: Vec<_> = found.iter().map(|(l, t)| (*l, t.transaction_id.as_str())).collect();
        assert_eq!(
            ids,
            [
                (Likeness::SameMerchantAndAmount, "same"),
                (Likeness::SameMerchant, "shop"),
                (Likeness::SameAmount, "sum"),
            ]
        );
    }
}

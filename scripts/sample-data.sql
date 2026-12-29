-- Made-up data for looking at the app, run over the fixture database (schema v9) by
--   HARNESS_SQL=scripts/sample-data.sql scripts/ui-harness.sh start
-- Dates are relative to today, so the current month is never empty. It adds Plaid
-- categories (both levels, only the first, and none), all four ways a category is chosen,
-- a PayPal purchase with its card charge, a charge that paid for three Amazon items, a
-- refund, interest earned and charged, pending and struck-through rows, long category
-- names, two budgets, two rules, and balances for the last 45 days. All of it is made up.

INSERT INTO categories (category_id, name, counts_toward_spend) VALUES
    (101, 'home-improvement-and-maintenance-supplies', 1),
    (102, 'bank-fees-and-interest', 1);
INSERT INTO transaction_categories (transaction_category_id, name, budget_category_id, description) VALUES
    (101, 'kitchen-and-household-consumables-restock', 101, 'Foil, sponges, filters'),
    (102, 'interest-and-fees', 102, NULL);
INSERT INTO budgets (category_id, period_kind, cap_cents, currency, effective_from) VALUES
    (101, 'month', 15000, 'USD', '2026-01-01'),
    (3, 'month', 12000, 'USD', '2026-01-01');
INSERT INTO rules (rule_id, priority, field, pattern, match_kind, min_cents, max_cents,
    currency, transaction_category_id, created_from, enabled) VALUES
    (101, 100, 'merchant', 'blue bottle', 'contains', NULL, NULL, 'USD', 16, 'user', 1),
    (102, 110, 'name', 'online transfer', 'contains', 10000, 500000, 'USD', 10, 'user', 1);

-- amount: in cents, negative is money out. day: the day of this month, moved back to today
-- when it is later than that. category: the transaction category's id, NULL for none yet.
CREATE TEMP TABLE sample (
    id TEXT, account TEXT, amount INTEGER, day INTEGER, name TEXT, merchant TEXT,
    pfc1 TEXT, pfc2 TEXT, pending INTEGER, category INTEGER, source TEXT
);
INSERT INTO sample VALUES
    ('x-rent', 'acct-1', -185000, 1, 'OAKWOOD APTS RENT', 'Oakwood Apartments', 'RENT_AND_UTILITIES', 'RENT_AND_UTILITIES_RENT', 0, 6, 'manual'),
    ('x-pay', 'acct-1', 310000, 1, 'ACME CORP PAYROLL', 'Acme Corp', 'INCOME', 'INCOME_WAGES', 0, 7, 'rule'),
    ('x-power', 'acct-1', -9642, 3, 'CITY POWER AND LIGHT', 'City Power', 'RENT_AND_UTILITIES', 'RENT_AND_UTILITIES_GAS_AND_ELECTRICITY', 0, 14, 'jev'),
    ('x-coffee-1', 'card-1', -675, 2, 'SQ *BLUE BOTTLE 114', 'Blue Bottle Coffee', 'FOOD_AND_DRINK', 'FOOD_AND_DRINK_COFFEE', 0, 16, 'rule'),
    ('x-coffee-2', 'card-1', -540, 9, 'SQ *BLUE BOTTLE 114', 'Blue Bottle Coffee', 'FOOD_AND_DRINK', 'FOOD_AND_DRINK_COFFEE', 0, 16, 'rule'),
    ('x-coffee-3', 'card-3', -1280, 16, 'SQ *BLUE BOTTLE 207', 'Blue Bottle Coffee', 'FOOD_AND_DRINK', 'FOOD_AND_DRINK_COFFEE', 0, 2, 'manual'),
    ('x-grocery-1', 'card-1', -7834, 5, 'TRADER JOES 552', 'Trader Joe''s', 'FOOD_AND_DRINK', 'FOOD_AND_DRINK_GROCERIES', 0, 4, 'jev'),
    ('x-grocery-2', 'card-1', -6120, 19, 'TRADER JOES 552', 'Trader Joe''s', 'FOOD_AND_DRINK', 'FOOD_AND_DRINK_GROCERIES', 0, 4, 'inherited'),
    ('x-netflix', 'card-1', -1549, 6, 'NETFLIX.COM', 'Netflix', 'ENTERTAINMENT', 'ENTERTAINMENT_TV_AND_MOVIES', 0, 9, 'jev'),
    ('x-hardware', 'card-3', -4218, 7, 'ACE HARDWARE 0042 SPRINGFIELD MAIN STREET STORE PURCHASE', 'Ace Hardware', 'HOME_IMPROVEMENT', NULL, 0, 101, 'manual'),
    ('x-target', 'card-1', -5999, 8, 'TARGET 00012345', 'Target', 'GENERAL_MERCHANDISE', 'GENERAL_MERCHANDISE_SUPERSTORES', 0, 8, 'jev'),
    ('x-target-refund', 'card-1', 2499, 12, 'TARGET 00012345 RETURN', 'Target', 'GENERAL_MERCHANDISE', 'GENERAL_MERCHANDISE_SUPERSTORES', 0, 8, 'jev'),
    ('x-interest', 'acct-1', 123, 4, 'INTEREST PAYMENT', NULL, 'INCOME', 'INCOME_INTEREST_EARNED', 0, 7, 'rule'),
    ('x-charge', 'card-1', -1250, 4, 'INTEREST CHARGE ON PURCHASES', NULL, 'BANK_FEES', 'BANK_FEES_INTEREST_CHARGE', 0, 102, 'jev'),
    ('x-transfer', 'acct-1', -50000, 10, 'ONLINE TRANSFER TO SAVINGS', NULL, 'TRANSFER_OUT', 'TRANSFER_OUT_SAVINGS', 0, 10, 'rule'),
    ('x-unknown', 'card-3', -2300, 11, 'PARKING METER 88', NULL, NULL, NULL, 0, NULL, NULL),
    ('x-pending-1', 'card-1', -2285, 27, 'UBER *TRIP', 'Uber', 'TRANSPORTATION', 'TRANSPORTATION_TAXIS_AND_RIDE_SHARES', 1, 11, 'jev'),
    ('x-pending-2', 'card-3', -6480, 28, 'LUIGIS TRATTORIA', 'Luigi''s', 'FOOD_AND_DRINK', 'FOOD_AND_DRINK_RESTAURANT', 1, NULL, NULL),
    -- A PayPal purchase and the card charge that paid for it.
    ('x-pp', 'paypal-1', -4599, 13, 'Payment to Clay and Kiln', 'Clay and Kiln', 'GENERAL_MERCHANDISE', NULL, 0, 8, 'jev'),
    ('x-pp-card', 'card-1', -4599, 14, 'PAYPAL *CLAYKILN', NULL, 'GENERAL_MERCHANDISE', NULL, 0, 8, 'jev'),
    -- One charge for three Amazon items.
    ('x-amzn', 'card-1', -6147, 17, 'AMZN Mktp US*2K4', 'Amazon', 'GENERAL_MERCHANDISE', 'GENERAL_MERCHANDISE_ONLINE_MARKETPLACES', 0, 8, 'jev'),
    ('amazon:901-1:S01:1', 'amazon-orders', -2349, 16, 'Stainless steel kettle', 'Amazon', NULL, NULL, 0, 101, 'manual'),
    ('amazon:901-1:S02:1', 'amazon-orders', -1899, 16, 'Coffee beans, 1 kg', 'Amazon', NULL, NULL, 0, 4, 'jev'),
    ('amazon:901-1:S03:1', 'amazon-orders', -1899, 16, 'Desk organiser', 'Amazon', NULL, NULL, 0, 8, 'rule');

CREATE TEMP TABLE dated AS
    SELECT *, date('now', 'localtime', 'start of month',
        '+' || (min(day, CAST(strftime('%d', 'now', 'localtime') AS INTEGER)) - 1) || ' days') AS on_date
    FROM sample;

INSERT INTO transactions (transaction_id, account_id, lineage_id, amount_cents, currency, date,
    period_date, name, merchant_name, plaid_pfc_primary, plaid_pfc_detailed, pending, raw_json,
    first_seen_at, updated_at)
SELECT id, account, id, amount, 'USD', on_date, on_date, name, merchant, pfc1, pfc2, pending,
    CASE WHEN account = 'amazon-orders' THEN '{"Order ID": "901-1", "card_last4": "1111"}' ELSE '{}' END,
    on_date || 'T12:00:00.000000+00:00', on_date || 'T12:00:00.000000+00:00'
FROM dated;

INSERT INTO classifications (transaction_id, transaction_category_id, source, confidence,
    rule_id, model, created_at, is_current)
SELECT id, category, source,
    CASE source WHEN 'jev' THEN 0.9 WHEN 'rule' THEN 1.0 END,
    CASE WHEN source = 'rule' THEN 101 END,
    CASE WHEN source = 'jev' THEN 'sample' END,
    on_date || 'T12:00:00.000000+00:00', 1
FROM dated WHERE category IS NOT NULL;

INSERT INTO transaction_links (detail_id, settlement_id, method, created_at)
SELECT detail, settlement, 'manual', strftime('%Y-%m-%dT%H:%M:%S.000000+00:00', 'now')
FROM (
    SELECT 'x-pp' AS detail, 'x-pp-card' AS settlement
    UNION ALL SELECT 'amazon:901-1:S01:1', 'x-amzn'
    UNION ALL SELECT 'amazon:901-1:S02:1', 'x-amzn'
    UNION ALL SELECT 'amazon:901-1:S03:1', 'x-amzn'
);

DROP TABLE dated;
DROP TABLE sample;

-- A balance a day for 45 days, so the net worth line has something to draw.
WITH RECURSIVE
    ago(n) AS (SELECT 0 UNION ALL SELECT n + 1 FROM ago WHERE n < 44),
    account(id, start, step, has_available, cap) AS (VALUES
        ('acct-1', 476543, -900, 1, NULL),
        ('paypal-1', 12040, -35, 1, NULL),
        ('card-1', 81234, -450, 0, 500000),
        ('card-3', 23110, -120, 0, 300000))
INSERT INTO balance_snapshots (account_id, taken_at, current_cents, available_cents, limit_cents, currency)
SELECT id, date('now', 'localtime', '-' || n || ' days') || 'T12:00:00.000000+00:00',
    start + step * n + (n % 7) * 1300,
    CASE WHEN has_available THEN start + step * n + (n % 7) * 1300 END, cap, 'USD'
FROM account, ago;

UPDATE sync_cursors SET last_synced_at = strftime('%Y-%m-%dT%H:%M:%S.000000+00:00', 'now');

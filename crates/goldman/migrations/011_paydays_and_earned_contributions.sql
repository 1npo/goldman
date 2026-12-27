-- Settings kept with the data, and money that contributions earn.
--
-- settings holds one JSON value per key, for choices that every device shares
-- (`paydays`: how often the user is paid, and one payday).
--
-- Interest or a dividend in a contribution category (Plaid's INCOME) is money added to
-- what was put away, so v_spend counts it as contributed, not as a refund that takes
-- from it. Money back out of savings, and refunds, still reduce it.

CREATE TABLE settings (
    key   TEXT PRIMARY KEY,
    value TEXT NOT NULL
) STRICT;

DROP VIEW v_budget_status;
DROP VIEW v_spend_by_transaction_category_month;
DROP VIEW v_spend_by_category_month;
DROP VIEW v_spend;

-- v_transactions as spending counts it: a linked refund has its purchase's day and
-- categories. A link whose purchase was removed is ignored. Every total reads this view.
-- In a contribution category, interest and dividends count as contributed.
CREATE VIEW v_spend AS
SELECT
    v.transaction_id,
    CASE
        WHEN own.is_contribution = 1 AND v.plaid_pfc_primary = 'INCOME'
            THEN -v.spend_cents
        ELSE v.spend_cents
    END AS spend_cents,
    v.currency,
    v.period_date,
    v.category_id,
    v.category_name,
    v.counts_toward_spend,
    v.transaction_category_id,
    v.transaction_category_name,
    NULL AS refunded_purchase_id
FROM v_transactions AS v
LEFT JOIN categories AS own ON own.category_id = v.category_id
WHERE NOT EXISTS (
    SELECT 1
    FROM refund_links AS r
    JOIN transactions AS p ON p.transaction_id = r.purchase_id
    WHERE r.refund_id = v.transaction_id AND p.removed_at IS NULL
)
UNION ALL
SELECT
    v.transaction_id,
    CASE
        WHEN c.is_contribution = 1 AND v.plaid_pfc_primary = 'INCOME'
            THEN -v.spend_cents
        ELSE v.spend_cents
    END,
    v.currency,
    coalesce(p.authorized_date, p.date),
    c.category_id,
    c.name,
    coalesce(c.counts_toward_spend, 1),
    tc.transaction_category_id,
    tc.name,
    p.transaction_id
FROM refund_links AS r
JOIN v_transactions AS v ON v.transaction_id = r.refund_id
JOIN transactions AS p ON p.transaction_id = r.purchase_id AND p.removed_at IS NULL
LEFT JOIN classifications AS cl ON cl.transaction_id = p.transaction_id AND cl.is_current = 1
LEFT JOIN transaction_categories AS tc
    ON tc.transaction_category_id = cl.transaction_category_id
LEFT JOIN categories AS c ON c.category_id = tc.budget_category_id;

CREATE VIEW v_spend_by_category_month AS
SELECT
    substr(period_date, 1, 7) AS month,
    category_id,
    coalesce(category_name, 'unclassified') AS category_name,
    sum(spend_cents) AS spend_cents,
    count(*) AS transaction_count
FROM v_spend
WHERE counts_toward_spend = 1
GROUP BY month, category_id;

-- Spend per calendar month and transaction category, for the same transactions.
CREATE VIEW v_spend_by_transaction_category_month AS
SELECT
    substr(period_date, 1, 7) AS month,
    transaction_category_id,
    coalesce(transaction_category_name, 'unclassified') AS transaction_category_name,
    category_id,
    category_name,
    sum(spend_cents) AS spend_cents,
    count(*) AS transaction_count
FROM v_spend
WHERE counts_toward_spend = 1
GROUP BY month, transaction_category_id;

-- Budget status for the current calendar month (the database host's local time), for
-- monthly budgets in effect on the month's first day.
CREATE VIEW v_budget_status AS
WITH
    month AS (
        SELECT
            date('now', 'localtime', 'start of month') AS period_start,
            date('now', 'localtime', 'start of month', '+1 month') AS period_end
    ),
    in_effect AS (
        SELECT
            b.*,
            row_number() OVER (
                PARTITION BY b.category_id ORDER BY b.effective_from DESC, b.budget_id DESC
            ) AS recency
        FROM budgets AS b, month
        WHERE b.effective_from <= month.period_start
    ),
    spent AS (
        SELECT v.category_id, sum(v.spend_cents) AS spent_cents
        FROM v_spend AS v, month
        WHERE v.period_date >= month.period_start
          AND v.period_date < month.period_end
          AND v.counts_toward_spend = 1
          AND v.category_id IS NOT NULL
        GROUP BY v.category_id
    )
SELECT
    month.period_start,
    month.period_end,
    c.category_id,
    c.name AS category_name,
    e.budget_id,
    e.cap_cents,
    coalesce(s.spent_cents, 0) AS spent_cents,
    e.cap_cents - coalesce(s.spent_cents, 0) AS remaining_cents,
    round(coalesce(s.spent_cents, 0) * 1.0 / e.cap_cents, 4) AS fraction
FROM in_effect AS e
JOIN categories AS c ON c.category_id = e.category_id
CROSS JOIN month
LEFT JOIN spent AS s ON s.category_id = e.category_id
WHERE e.recency = 1
  AND e.cap_cents IS NOT NULL
  AND e.period_kind = 'month'
  AND c.archived_at IS NULL;

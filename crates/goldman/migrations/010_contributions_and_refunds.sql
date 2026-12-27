-- Contributions, and refunds linked to what they refund.
--
-- categories.is_contribution marks a budget category whose cap is a target to reach
-- (savings, donations) rather than a limit to stay under. A category already named
-- `contributions` is taken to be one.
--
-- refund_links says "this refund gives back money spent on that purchase". Unlike
-- transaction_links it hides neither side: both stay listed, and the refund's amount
-- counts under the purchase's category and on the purchase's day, whatever category the
-- refund itself has. A refund has at most one purchase; a purchase may have several
-- refunds. A pair unlinked by hand is remembered in transaction_link_rejections.

ALTER TABLE categories
    ADD COLUMN is_contribution INTEGER NOT NULL DEFAULT 0
    CHECK (is_contribution IN (0, 1));

UPDATE categories SET is_contribution = 1
WHERE name = 'contributions' AND counts_toward_spend = 1;

CREATE TABLE refund_links (
    refund_id   TEXT PRIMARY KEY REFERENCES transactions (transaction_id),
    purchase_id TEXT NOT NULL REFERENCES transactions (transaction_id),
    method      TEXT NOT NULL CHECK (method IN ('auto', 'manual')),
    created_at  TEXT NOT NULL,
    CHECK (refund_id <> purchase_id)
) STRICT;

CREATE INDEX refund_links_purchase ON refund_links (purchase_id);

DROP VIEW v_budget_status;
DROP VIEW v_spend_by_transaction_category_month;
DROP VIEW v_spend_by_category_month;

-- v_transactions as spending counts it: a linked refund has its purchase's day and
-- categories. A link whose purchase was removed is ignored. Every total reads this view.
CREATE VIEW v_spend AS
SELECT
    v.transaction_id,
    v.spend_cents,
    v.currency,
    v.period_date,
    v.category_id,
    v.category_name,
    v.counts_toward_spend,
    v.transaction_category_id,
    v.transaction_category_name,
    NULL AS refunded_purchase_id
FROM v_transactions AS v
WHERE NOT EXISTS (
    SELECT 1
    FROM refund_links AS r
    JOIN transactions AS p ON p.transaction_id = r.purchase_id
    WHERE r.refund_id = v.transaction_id AND p.removed_at IS NULL
)
UNION ALL
SELECT
    v.transaction_id,
    v.spend_cents,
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

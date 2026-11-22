-- Views for analytics and ad-hoc queries (sqlite3, DuckDB, Datasette). Their names
-- and columns are a contract: change them only with a new migration and a docs update.

-- Current transactions (not removed), with their current category.
-- spend_cents is the outflow as a positive number (refunds are negative).
CREATE VIEW v_transactions AS
SELECT
    t.transaction_id,
    t.account_id,
    a.item_id,
    a.name AS account_name,
    t.lineage_id,
    t.pending_transaction_id,
    t.amount_cents,
    -t.amount_cents AS spend_cents,
    t.currency,
    t.date,
    t.authorized_date,
    t.period_date,
    t.name,
    t.merchant_name,
    t.plaid_pfc_primary,
    t.plaid_pfc_detailed,
    t.pending,
    cl.category_id,
    c.name AS category_name,
    coalesce(c.counts_toward_spend, 1) AS counts_toward_spend,
    cl.source AS classification_source,
    cl.confidence AS classification_confidence,
    t.first_seen_at,
    t.updated_at
FROM transactions AS t
JOIN accounts AS a ON a.account_id = t.account_id
LEFT JOIN classifications AS cl ON cl.transaction_id = t.transaction_id AND cl.is_current = 1
LEFT JOIN categories AS c ON c.category_id = cl.category_id
WHERE t.removed_at IS NULL;

-- Spend per calendar month ('YYYY-MM') and category, for categories that count toward
-- spend. category_id is NULL (name 'Unclassified') for transactions not yet classified.
CREATE VIEW v_spend_by_category_month AS
SELECT
    substr(period_date, 1, 7) AS month,
    category_id,
    coalesce(category_name, 'Unclassified') AS category_name,
    sum(spend_cents) AS spend_cents,
    count(*) AS transaction_count
FROM v_transactions
WHERE counts_toward_spend = 1
GROUP BY month, category_id;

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
        FROM v_transactions AS v, month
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

-- Transactions waiting for a category: never classified, or classified with no
-- category (low confidence or classifier error). Oldest first with ORDER BY period_date.
CREATE VIEW v_review_queue AS
SELECT
    transaction_id,
    account_name,
    period_date,
    amount_cents,
    spend_cents,
    currency,
    name,
    merchant_name,
    plaid_pfc_primary,
    plaid_pfc_detailed,
    pending,
    classification_source,
    classification_confidence
FROM v_transactions
WHERE category_id IS NULL;

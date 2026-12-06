-- Data sources beyond Plaid, and links between a purchase's records.
--
-- items.source says where an Item's data comes from: 'plaid' (the default, so every
-- existing row keeps its meaning) or 'amazon' (an order-history export).
--
-- transaction_links says "this settlement transaction (a bank or card charge) is
-- explained by these detail transactions" (Amazon order lines, PayPal payments). A
-- detail has at most one settlement; a settlement has many details. A settlement with
-- at least one live detail is superseded: v_transactions leaves it out, so the details
-- carry the spend. Nothing is deleted: removing the link brings the settlement back.

ALTER TABLE items
    ADD COLUMN source TEXT NOT NULL DEFAULT 'plaid'
    CHECK (source IN ('plaid', 'amazon'));

CREATE TABLE transaction_links (
    detail_id     TEXT PRIMARY KEY REFERENCES transactions (transaction_id),
    settlement_id TEXT NOT NULL REFERENCES transactions (transaction_id),
    method        TEXT NOT NULL CHECK (method IN ('auto', 'manual')),
    confidence    REAL,
    created_at    TEXT NOT NULL,
    CHECK (detail_id <> settlement_id)
) STRICT;

CREATE INDEX transaction_links_settlement ON transaction_links (settlement_id);

-- Views are redefined from the bottom up, because they depend on v_transactions.
DROP VIEW v_review_queue;
DROP VIEW v_budget_status;
DROP VIEW v_spend_by_category_month;
DROP VIEW v_transactions;

-- Current transactions (not removed, not superseded), with their current category.
-- spend_cents is the outflow as a positive number (refunds are negative).
-- linked_settlement_id is set on a detail that has been linked to its settlement.
-- A link whose detail was removed is ignored: it does not hide its settlement.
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
    t.updated_at,
    tl.settlement_id AS linked_settlement_id
FROM transactions AS t
JOIN accounts AS a ON a.account_id = t.account_id
LEFT JOIN classifications AS cl ON cl.transaction_id = t.transaction_id AND cl.is_current = 1
LEFT JOIN categories AS c ON c.category_id = cl.category_id
LEFT JOIN transaction_links AS tl ON tl.detail_id = t.transaction_id
WHERE t.removed_at IS NULL
  AND NOT EXISTS (
      SELECT 1
      FROM transaction_links AS l
      JOIN transactions AS d ON d.transaction_id = l.detail_id
      WHERE l.settlement_id = t.transaction_id AND d.removed_at IS NULL
  );

CREATE VIEW v_spend_by_category_month AS
SELECT
    substr(period_date, 1, 7) AS month,
    category_id,
    coalesce(category_name, 'unclassified') AS category_name,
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

CREATE VIEW v_review_queue AS
SELECT
    v.transaction_id,
    v.account_name,
    v.period_date,
    v.amount_cents,
    v.spend_cents,
    v.currency,
    v.name,
    v.merchant_name,
    v.plaid_pfc_primary,
    v.plaid_pfc_detailed,
    v.pending,
    v.classification_source,
    v.classification_confidence,
    cl.suggested_category_id,
    sc.name AS suggested_category_name
FROM v_transactions AS v
LEFT JOIN classifications AS cl
    ON cl.transaction_id = v.transaction_id AND cl.is_current = 1
LEFT JOIN categories AS sc ON sc.category_id = cl.suggested_category_id
WHERE v.category_id IS NULL;

-- Every link with both ends, for ad-hoc queries.
CREATE VIEW v_transaction_links AS
SELECT
    l.detail_id,
    d.name AS detail_name,
    d.amount_cents AS detail_cents,
    d.period_date AS detail_date,
    l.settlement_id,
    s.name AS settlement_name,
    s.amount_cents AS settlement_cents,
    s.period_date AS settlement_date,
    l.method,
    l.confidence,
    l.created_at
FROM transaction_links AS l
JOIN transactions AS d ON d.transaction_id = l.detail_id
JOIN transactions AS s ON s.transaction_id = l.settlement_id;

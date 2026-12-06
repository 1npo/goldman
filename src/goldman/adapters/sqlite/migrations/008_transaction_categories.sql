-- Two levels of category.
--
-- A transaction category is what the classifier and the rules choose: as fine as the
-- user likes (utility-electric, utility-gas). Each one belongs to one budget category
-- (the existing `categories` table), which is where budgets and spend reports group.
--
-- Every existing category becomes a transaction category of the same name and id that
-- belongs to itself, so spend and budgets come out exactly as before until the user
-- splits a category.
--
-- classifications and rules pointed at categories; they now point at transaction
-- categories, so both tables are rebuilt. classifications goes first (it refers to
-- rules) and the rows wait in side tables meanwhile.

CREATE TABLE transaction_categories (
    transaction_category_id INTEGER PRIMARY KEY,
    name                    TEXT NOT NULL UNIQUE COLLATE NOCASE,
    budget_category_id      INTEGER NOT NULL REFERENCES categories (category_id),
    description             TEXT,
    archived_at             TEXT
) STRICT;

CREATE INDEX transaction_categories_budget
    ON transaction_categories (budget_category_id);

INSERT INTO transaction_categories
    (transaction_category_id, name, budget_category_id, description, archived_at)
SELECT category_id, name, category_id, description, archived_at FROM categories;

-- Views depend on classifications, so they are redefined from the bottom up.
DROP VIEW v_review_queue;
DROP VIEW v_budget_status;
DROP VIEW v_spend_by_category_month;
DROP VIEW v_transactions;

CREATE TABLE old_classifications AS SELECT * FROM classifications;
CREATE TABLE old_rules AS SELECT * FROM rules;
DROP TABLE classifications;
DROP TABLE rules;

CREATE TABLE rules (
    rule_id                 INTEGER PRIMARY KEY,
    priority                INTEGER NOT NULL,
    field                   TEXT NOT NULL
        CHECK (field IN ('merchant', 'name', 'plaid_pfc', 'account')),
    pattern                 TEXT NOT NULL,
    match_kind              TEXT NOT NULL CHECK (match_kind IN ('exact', 'contains', 'regex')),
    min_cents               INTEGER,
    max_cents               INTEGER,
    currency                TEXT NOT NULL,
    transaction_category_id INTEGER NOT NULL
        REFERENCES transaction_categories (transaction_category_id),
    created_from            TEXT NOT NULL CHECK (created_from IN ('manual_correction', 'user')),
    enabled                 INTEGER NOT NULL CHECK (enabled IN (0, 1))
) STRICT;

INSERT INTO rules
SELECT rule_id, priority, field, pattern, match_kind, min_cents, max_cents, currency,
       category_id, created_from, enabled
FROM old_rules;

CREATE TABLE classifications (
    id                                INTEGER PRIMARY KEY,
    transaction_id                    TEXT NOT NULL REFERENCES transactions (transaction_id),
    transaction_category_id           INTEGER
        REFERENCES transaction_categories (transaction_category_id),
    source                            TEXT NOT NULL
        CHECK (source IN ('rule', 'jev', 'manual', 'inherited')),
    confidence                        REAL,
    rule_id                           INTEGER REFERENCES rules (rule_id),
    model                             TEXT,
    created_at                        TEXT NOT NULL,
    is_current                        INTEGER NOT NULL CHECK (is_current IN (0, 1)),
    suggested_transaction_category_id INTEGER
        REFERENCES transaction_categories (transaction_category_id)
) STRICT;

INSERT INTO classifications
SELECT id, transaction_id, category_id, source, confidence, rule_id, model, created_at,
       is_current, suggested_category_id
FROM old_classifications;

DROP TABLE old_classifications;
DROP TABLE old_rules;

CREATE INDEX classifications_transaction ON classifications (transaction_id);
CREATE UNIQUE INDEX classifications_one_current
    ON classifications (transaction_id) WHERE is_current = 1;

-- Current transactions (not removed, not superseded), with their current transaction
-- category and the budget category it belongs to. category_id / category_name and
-- counts_toward_spend are the budget category's, as before, so spend and budgets group
-- the same way; transaction_category_id / transaction_category_name are the finer one.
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
    c.category_id,
    c.name AS category_name,
    coalesce(c.counts_toward_spend, 1) AS counts_toward_spend,
    cl.source AS classification_source,
    cl.confidence AS classification_confidence,
    t.first_seen_at,
    t.updated_at,
    tl.settlement_id AS linked_settlement_id,
    tc.transaction_category_id,
    tc.name AS transaction_category_name
FROM transactions AS t
JOIN accounts AS a ON a.account_id = t.account_id
LEFT JOIN classifications AS cl ON cl.transaction_id = t.transaction_id AND cl.is_current = 1
LEFT JOIN transaction_categories AS tc
    ON tc.transaction_category_id = cl.transaction_category_id
LEFT JOIN categories AS c ON c.category_id = tc.budget_category_id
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
FROM v_transactions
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

-- Transactions waiting for a transaction category: never classified, or classified with
-- none (low confidence or classifier error), with the classifier's guess if any.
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
    cl.suggested_transaction_category_id,
    sc.name AS suggested_transaction_category_name
FROM v_transactions AS v
LEFT JOIN classifications AS cl
    ON cl.transaction_id = v.transaction_id AND cl.is_current = 1
LEFT JOIN transaction_categories AS sc
    ON sc.transaction_category_id = cl.suggested_transaction_category_id
WHERE v.transaction_category_id IS NULL;

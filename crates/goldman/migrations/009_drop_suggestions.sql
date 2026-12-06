-- The classifier's answer is always kept, so a classification no longer carries a
-- suggested transaction category. The column is a foreign key, which SQLite's
-- DROP COLUMN refuses, so classifications is rebuilt. v_review_queue loses the
-- suggestion columns; the views that read classifications by name keep working once
-- the table is back.

DROP VIEW v_review_queue;

CREATE TABLE old_classifications AS SELECT * FROM classifications;
DROP TABLE classifications;

CREATE TABLE classifications (
    id                      INTEGER PRIMARY KEY,
    transaction_id          TEXT NOT NULL REFERENCES transactions (transaction_id),
    transaction_category_id INTEGER
        REFERENCES transaction_categories (transaction_category_id),
    source                  TEXT NOT NULL
        CHECK (source IN ('rule', 'jev', 'manual', 'inherited')),
    confidence              REAL,
    rule_id                 INTEGER REFERENCES rules (rule_id),
    model                   TEXT,
    created_at              TEXT NOT NULL,
    is_current              INTEGER NOT NULL CHECK (is_current IN (0, 1))
) STRICT;

INSERT INTO classifications
SELECT id, transaction_id, transaction_category_id, source, confidence, rule_id, model,
       created_at, is_current
FROM old_classifications;

DROP TABLE old_classifications;

CREATE INDEX classifications_transaction ON classifications (transaction_id);
CREATE UNIQUE INDEX classifications_one_current
    ON classifications (transaction_id) WHERE is_current = 1;

-- Current transactions with no transaction category: the classifier failed, or there
-- is no classifier.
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
    v.classification_confidence
FROM v_transactions AS v
WHERE v.transaction_category_id IS NULL;

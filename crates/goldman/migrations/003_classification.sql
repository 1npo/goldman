-- Classification support: a category description for the classifier, and the
-- classifier's best guess on rows queued for review (category_id NULL).

ALTER TABLE categories ADD COLUMN description TEXT;
ALTER TABLE classifications
    ADD COLUMN suggested_category_id INTEGER REFERENCES categories (category_id);

-- The review queue now shows the suggestion. The new columns come last.
DROP VIEW v_review_queue;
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

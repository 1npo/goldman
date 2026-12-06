BEGIN TRANSACTION;
CREATE TABLE accounts (
    account_id    TEXT PRIMARY KEY,
    item_id       TEXT NOT NULL REFERENCES items (item_id),
    name          TEXT NOT NULL,
    official_name TEXT,
    mask          TEXT,
    type          TEXT NOT NULL,
    subtype       TEXT,
    retired_at    TEXT
) STRICT;
INSERT INTO "accounts" VALUES('acct-1','item-1','Checking','Plaid Checking','0000','depository','checking',NULL);
INSERT INTO "accounts" VALUES('acct-2','item-2','Card',NULL,'1111','credit','credit card','2026-11-21T15:00:00.000000+00:00');
CREATE TABLE balance_snapshots (
    snapshot_id     INTEGER PRIMARY KEY,
    account_id      TEXT NOT NULL REFERENCES accounts (account_id),
    taken_at        TEXT NOT NULL,
    current_cents   INTEGER,
    available_cents INTEGER,
    limit_cents     INTEGER,
    currency        TEXT NOT NULL
) STRICT;
CREATE TABLE budgets (
    budget_id       INTEGER PRIMARY KEY,
    category_id     INTEGER NOT NULL REFERENCES categories (category_id),
    period_kind     TEXT NOT NULL
        CHECK (period_kind IN ('day', 'week', 'month', 'quarter', 'year')),
    cap_cents       INTEGER CHECK (cap_cents > 0),
    currency        TEXT NOT NULL,
    effective_from  TEXT NOT NULL,
    thresholds_json TEXT
) STRICT;
INSERT INTO "budgets" VALUES(1,1,'month',30000,'USD','2026-01-01','[0.5, 1.0]');
INSERT INTO "budgets" VALUES(2,2,'month',NULL,'USD','2026-01-01',NULL);
CREATE TABLE categories (
    category_id         INTEGER PRIMARY KEY,
    name                TEXT NOT NULL UNIQUE COLLATE NOCASE,
    counts_toward_spend INTEGER NOT NULL CHECK (counts_toward_spend IN (0, 1)),
    archived_at         TEXT
, description TEXT) STRICT;
INSERT INTO "categories" VALUES(1,'Dining',1,NULL,NULL);
INSERT INTO "categories" VALUES(2,'Rent',1,NULL,NULL);
INSERT INTO "categories" VALUES(3,'Unclassified',1,'2026-11-21T15:00:00.000000+00:00',NULL);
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
INSERT INTO "classifications" VALUES(1,'txn-1',1,'rule',NULL,1,NULL,'2026-11-21T15:00:00.000000+00:00',1,NULL);
INSERT INTO "classifications" VALUES(2,'txn-2',2,'jev',0.93,NULL,'jev-1','2026-11-21T15:00:00.000000+00:00',0,NULL);
INSERT INTO "classifications" VALUES(3,'txn-2',2,'manual',NULL,NULL,NULL,'2026-11-21T15:00:00.000000+00:00',1,NULL);
CREATE TABLE items (
    item_id          TEXT PRIMARY KEY,
    institution_id   TEXT,
    institution_name TEXT,
    status           TEXT NOT NULL
        CHECK (status IN ('ok', 'login_required', 'pending_disconnect', 'removed')),
    error_code       TEXT,
    updated_at       TEXT NOT NULL
, source TEXT NOT NULL DEFAULT 'plaid'
    CHECK (source IN ('plaid', 'amazon'))) STRICT;
INSERT INTO "items" VALUES('item-1','ins_1','First Bank','ok',NULL,'2026-11-21T15:00:00.000000+00:00','plaid');
INSERT INTO "items" VALUES('item-2','ins_2','Second Bank','login_required','ITEM_LOGIN_REQUIRED','2026-11-21T15:00:00.000000+00:00','plaid');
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
INSERT INTO "rules" VALUES(1,10,'merchant','Coffee','contains',NULL,2000,'USD',1,'user',1);
CREATE TABLE sent_log (
    id           INTEGER PRIMARY KEY,
    kind         TEXT NOT NULL,
    period_start TEXT NOT NULL DEFAULT '',
    category_id  TEXT NOT NULL DEFAULT '',
    threshold    TEXT NOT NULL DEFAULT '',
    subject_id   TEXT NOT NULL DEFAULT '',
    status       TEXT NOT NULL CHECK (status IN ('claimed', 'sent')),
    claimed_at   TEXT NOT NULL,
    sent_at      TEXT,
    UNIQUE (kind, period_start, category_id, threshold, subject_id)
) STRICT;
INSERT INTO "sent_log" VALUES(1,'budget','2026-11-01','1','0.5','','sent','2026-11-21T15:00:00.000000+00:00','2026-11-21T15:00:00.000000+00:00');
CREATE TABLE sync_cursors (
    item_id        TEXT PRIMARY KEY REFERENCES items (item_id),
    cursor         TEXT NOT NULL,
    last_synced_at TEXT NOT NULL
) STRICT;
INSERT INTO "sync_cursors" VALUES('item-1','cursor-abc','2026-11-21T15:00:00.000000+00:00');
CREATE TABLE transaction_categories (
    transaction_category_id INTEGER PRIMARY KEY,
    name                    TEXT NOT NULL UNIQUE COLLATE NOCASE,
    budget_category_id      INTEGER NOT NULL REFERENCES categories (category_id),
    description             TEXT,
    archived_at             TEXT
) STRICT;
INSERT INTO "transaction_categories" VALUES(1,'Dining',1,NULL,NULL);
INSERT INTO "transaction_categories" VALUES(2,'Rent',2,NULL,NULL);
INSERT INTO "transaction_categories" VALUES(3,'Unclassified',3,NULL,'2026-11-21T15:00:00.000000+00:00');
CREATE TABLE transaction_link_rejections (
    detail_id     TEXT NOT NULL REFERENCES transactions (transaction_id),
    settlement_id TEXT NOT NULL REFERENCES transactions (transaction_id),
    created_at    TEXT NOT NULL,
    PRIMARY KEY (detail_id, settlement_id)
) STRICT;
CREATE TABLE transaction_links (
    detail_id     TEXT PRIMARY KEY REFERENCES transactions (transaction_id),
    settlement_id TEXT NOT NULL REFERENCES transactions (transaction_id),
    method        TEXT NOT NULL CHECK (method IN ('auto', 'manual')),
    confidence    REAL,
    created_at    TEXT NOT NULL,
    CHECK (detail_id <> settlement_id)
) STRICT;
CREATE TABLE transactions (
    transaction_id         TEXT PRIMARY KEY,
    account_id             TEXT NOT NULL REFERENCES accounts (account_id),
    lineage_id             TEXT NOT NULL,
    pending_transaction_id TEXT,
    amount_cents           INTEGER NOT NULL,
    currency               TEXT NOT NULL,
    date                   TEXT NOT NULL,
    authorized_date        TEXT,
    period_date            TEXT NOT NULL,
    name                   TEXT NOT NULL,
    merchant_name          TEXT,
    plaid_pfc_primary      TEXT,
    plaid_pfc_detailed     TEXT,
    pending                INTEGER NOT NULL CHECK (pending IN (0, 1)),
    raw_json               TEXT NOT NULL,
    first_seen_at          TEXT NOT NULL,
    updated_at             TEXT NOT NULL,
    removed_at             TEXT
) STRICT;
INSERT INTO "transactions" VALUES('txn-1','acct-1','txn-1',NULL,-1234,'USD','2026-11-20','2026-11-19','2026-11-19','COFFEE SHOP','Coffee Shop','FOOD_AND_DRINK','FOOD_AND_DRINK_COFFEE',0,'{}','2026-11-21T15:00:00.000000+00:00','2026-11-21T15:00:00.000000+00:00',NULL);
INSERT INTO "transactions" VALUES('txn-2','acct-2','txn-2',NULL,-50000,'USD','2026-11-18',NULL,'2026-11-18','Rent',NULL,'RENT_AND_UTILITIES',NULL,0,'{"note": "it''s"}','2026-11-21T15:00:00.000000+00:00','2026-11-21T15:00:00.000000+00:00',NULL);
INSERT INTO "transactions" VALUES('txn-3','acct-1','txn-3','txn-0',250000,'USD','2026-11-15',NULL,'2026-11-15','Payroll',NULL,'INCOME','INCOME_WAGES',1,'{}','2026-11-21T15:00:00.000000+00:00','2026-11-21T15:00:00.000000+00:00','2026-11-21T15:00:00.000000+00:00');
CREATE INDEX accounts_item ON accounts (item_id);
CREATE INDEX transactions_period_date ON transactions (period_date);
CREATE INDEX transactions_lineage ON transactions (lineage_id);
CREATE INDEX transactions_account ON transactions (account_id);
CREATE INDEX budgets_category ON budgets (category_id, effective_from);
CREATE INDEX sent_log_claimed_at ON sent_log (claimed_at);
CREATE INDEX balance_snapshots_account ON balance_snapshots (account_id, taken_at);
CREATE VIEW v_account_balances AS
SELECT
    a.account_id,
    i.institution_name,
    a.name AS account_name,
    a.official_name,
    a.mask,
    a.type,
    a.subtype,
    a.type IN ('credit', 'loan') AS is_liability,
    b.taken_at,
    b.current_cents,
    b.available_cents,
    b.limit_cents,
    b.currency
FROM accounts AS a
JOIN items AS i ON i.item_id = a.item_id
JOIN balance_snapshots AS b ON b.snapshot_id = (
    SELECT s.snapshot_id FROM balance_snapshots AS s
    WHERE s.account_id = a.account_id
    ORDER BY s.taken_at DESC, s.snapshot_id DESC
    LIMIT 1
)
WHERE a.retired_at IS NULL;
CREATE INDEX transaction_links_settlement ON transaction_links (settlement_id);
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
CREATE INDEX transaction_categories_budget
    ON transaction_categories (budget_category_id);
CREATE INDEX classifications_transaction ON classifications (transaction_id);
CREATE UNIQUE INDEX classifications_one_current
    ON classifications (transaction_id) WHERE is_current = 1;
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
    cl.suggested_transaction_category_id,
    sc.name AS suggested_transaction_category_name
FROM v_transactions AS v
LEFT JOIN classifications AS cl
    ON cl.transaction_id = v.transaction_id AND cl.is_current = 1
LEFT JOIN transaction_categories AS sc
    ON sc.transaction_category_id = cl.suggested_transaction_category_id
WHERE v.transaction_category_id IS NULL;
COMMIT;
PRAGMA user_version = 8;

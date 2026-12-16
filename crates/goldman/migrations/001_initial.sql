-- Every table. Money is INTEGER cents (positive = money in); calendar days are ISO
-- 'YYYY-MM-DD' TEXT; timestamps are UTC ISO 8601 TEXT with microseconds, so they
-- sort as text.

CREATE TABLE items (
    item_id          TEXT PRIMARY KEY,
    institution_id   TEXT,
    institution_name TEXT,
    status           TEXT NOT NULL
        CHECK (status IN ('ok', 'login_required', 'pending_disconnect', 'removed')),
    error_code       TEXT,
    updated_at       TEXT NOT NULL
) STRICT;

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

CREATE INDEX accounts_item ON accounts (item_id);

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

CREATE INDEX transactions_period_date ON transactions (period_date);
CREATE INDEX transactions_lineage ON transactions (lineage_id);
CREATE INDEX transactions_account ON transactions (account_id);

CREATE TABLE categories (
    category_id         INTEGER PRIMARY KEY,
    name                TEXT NOT NULL UNIQUE COLLATE NOCASE,
    counts_toward_spend INTEGER NOT NULL CHECK (counts_toward_spend IN (0, 1)),
    archived_at         TEXT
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

CREATE INDEX budgets_category ON budgets (category_id, effective_from);

CREATE TABLE rules (
    rule_id      INTEGER PRIMARY KEY,
    priority     INTEGER NOT NULL,
    field        TEXT NOT NULL CHECK (field IN ('merchant', 'name', 'plaid_pfc', 'account')),
    pattern      TEXT NOT NULL,
    match_kind   TEXT NOT NULL CHECK (match_kind IN ('exact', 'contains', 'regex')),
    min_cents    INTEGER,
    max_cents    INTEGER,
    currency     TEXT NOT NULL,
    category_id  INTEGER NOT NULL REFERENCES categories (category_id),
    created_from TEXT NOT NULL CHECK (created_from IN ('manual_correction', 'user')),
    enabled      INTEGER NOT NULL CHECK (enabled IN (0, 1))
) STRICT;

CREATE TABLE classifications (
    id             INTEGER PRIMARY KEY,
    transaction_id TEXT NOT NULL REFERENCES transactions (transaction_id),
    category_id    INTEGER REFERENCES categories (category_id),
    source         TEXT NOT NULL CHECK (source IN ('rule', 'jev', 'manual', 'inherited')),
    confidence     REAL,
    rule_id        INTEGER REFERENCES rules (rule_id),
    model          TEXT,
    created_at     TEXT NOT NULL,
    is_current     INTEGER NOT NULL CHECK (is_current IN (0, 1))
) STRICT;

CREATE INDEX classifications_transaction ON classifications (transaction_id);
CREATE UNIQUE INDEX classifications_one_current
    ON classifications (transaction_id) WHERE is_current = 1;

CREATE TABLE sync_cursors (
    item_id        TEXT PRIMARY KEY REFERENCES items (item_id),
    cursor         TEXT NOT NULL,
    last_synced_at TEXT NOT NULL
) STRICT;

-- Key columns are NOT NULL with '' for "not applicable", so the UNIQUE key works
-- (SQLite treats NULLs as distinct). threshold is TEXT (Python repr of the float).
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

CREATE INDEX sent_log_claimed_at ON sent_log (claimed_at);

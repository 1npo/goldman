-- Account balances, one row per account per sync (from Plaid's /accounts/get, so as
-- fresh as the bank's last refresh). Money is INTEGER cents as Plaid reports it: on
-- credit and loan accounts `current_cents` is the amount owed, as a positive number.
-- Any of the three may be NULL when the institution does not report it.

CREATE TABLE balance_snapshots (
    snapshot_id     INTEGER PRIMARY KEY,
    account_id      TEXT NOT NULL REFERENCES accounts (account_id),
    taken_at        TEXT NOT NULL,
    current_cents   INTEGER,
    available_cents INTEGER,
    limit_cents     INTEGER,
    currency        TEXT NOT NULL
) STRICT;

CREATE INDEX balance_snapshots_account ON balance_snapshots (account_id, taken_at);

-- The newest balance of each account that is not retired, with its institution.
-- is_liability is 1 for credit and loan accounts, whose current_cents is owed money.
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

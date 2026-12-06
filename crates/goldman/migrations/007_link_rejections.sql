-- Pairs the user unlinked on purpose. An automatic link that was undone must not be
-- made again: reconcile never offers a rejected (detail, settlement) pair. A manual
-- link of the pair clears its rejection.

CREATE TABLE transaction_link_rejections (
    detail_id     TEXT NOT NULL REFERENCES transactions (transaction_id),
    settlement_id TEXT NOT NULL REFERENCES transactions (transaction_id),
    created_at    TEXT NOT NULL,
    PRIMARY KEY (detail_id, settlement_id)
) STRICT;

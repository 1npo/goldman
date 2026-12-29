-- Rules with several conditions.
--
-- A rule matches when every condition of any one of its groups holds: groups are joined
-- by "or", the conditions in one by "and". `field` amount is a range on the spend, either
-- end may be open; every other field is text.
--
-- Each existing rule becomes one group: its text condition, and its spend range, when it
-- had one, as an amount condition after it. Rule ids stay, so classifications keep naming
-- the rule that made them. Patterns are copied as they are, even one that doesn't compile
-- (such a rule is skipped, as before).

CREATE TABLE rule_conditions (
    rule_id   INTEGER NOT NULL REFERENCES rules (rule_id) ON DELETE CASCADE,
    group_no  INTEGER NOT NULL,
    position  INTEGER NOT NULL,
    field     TEXT NOT NULL
        CHECK (field IN ('merchant', 'name', 'plaid_pfc', 'account', 'amount')),
    op        TEXT NOT NULL
        CHECK (op IN ('contains', 'not_contains', 'exact', 'not_exact', 'regex', 'between')),
    value     TEXT,
    min_cents INTEGER,
    max_cents INTEGER,
    currency  TEXT,
    PRIMARY KEY (rule_id, group_no, position),
    CHECK (
        CASE field
            WHEN 'amount' THEN
                op = 'between' AND value IS NULL AND currency IS NOT NULL
                AND (min_cents IS NOT NULL OR max_cents IS NOT NULL)
            ELSE
                op <> 'between' AND value IS NOT NULL AND currency IS NULL
                AND min_cents IS NULL AND max_cents IS NULL
        END
    )
) STRICT;

INSERT INTO rule_conditions (rule_id, group_no, position, field, op, value)
SELECT rule_id, 0, 0, field, match_kind, pattern FROM rules;

INSERT INTO rule_conditions
    (rule_id, group_no, position, field, op, min_cents, max_cents, currency)
SELECT rule_id, 0, 1, 'amount', 'between', min_cents, max_cents, currency
FROM rules
WHERE min_cents IS NOT NULL OR max_cents IS NOT NULL;

ALTER TABLE rules DROP COLUMN field;
ALTER TABLE rules DROP COLUMN pattern;
ALTER TABLE rules DROP COLUMN match_kind;
ALTER TABLE rules DROP COLUMN min_cents;
ALTER TABLE rules DROP COLUMN max_cents;
ALTER TABLE rules DROP COLUMN currency;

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
INSERT INTO "accounts" VALUES('acct-1','item-1','Checking',NULL,'0000','depository','checking',NULL);
INSERT INTO "accounts" VALUES('card-1','item-1','Visa',NULL,'1111','credit','credit card',NULL);
INSERT INTO "accounts" VALUES('card-3','item-1','Mastercard',NULL,'3333','credit','credit card',NULL);
INSERT INTO "accounts" VALUES('paypal-1','item-1','PayPal',NULL,NULL,'depository','paypal',NULL);
INSERT INTO "accounts" VALUES('old-1','item-2','Old card',NULL,'2222','credit','credit card','2026-10-22T12:00:00.000000+00:00');
INSERT INTO "accounts" VALUES('amazon-orders','amazon','Amazon orders',NULL,NULL,'other','amazon',NULL);
CREATE TABLE balance_snapshots (
    snapshot_id     INTEGER PRIMARY KEY,
    account_id      TEXT NOT NULL REFERENCES accounts (account_id),
    taken_at        TEXT NOT NULL,
    current_cents   INTEGER,
    available_cents INTEGER,
    limit_cents     INTEGER,
    currency        TEXT NOT NULL
) STRICT;
INSERT INTO "balance_snapshots" VALUES(1,'acct-1','2026-10-12T12:00:00.000000+00:00',512000,511500,NULL,'USD');
INSERT INTO "balance_snapshots" VALUES(2,'acct-1','2026-11-11T12:00:00.000000+00:00',498050,497550,NULL,'USD');
INSERT INTO "balance_snapshots" VALUES(3,'acct-1','2026-11-20T12:00:00.000000+00:00',476543,476043,NULL,'USD');
INSERT INTO "balance_snapshots" VALUES(4,'card-1','2026-11-21T12:00:00.000000+00:00',81234,NULL,500000,'USD');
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
INSERT INTO "budgets" VALUES(1,1,'month',60000,'USD','2026-01-01',NULL);
INSERT INTO "budgets" VALUES(2,1,'month',50000,'USD','2026-11-15',NULL);
INSERT INTO "budgets" VALUES(3,2,'week',10000,'USD','2026-01-01',NULL);
INSERT INTO "budgets" VALUES(4,4,'month',30000,'USD','2026-06-01','[0.25, 0.75]');
INSERT INTO "budgets" VALUES(5,8,'month',8000,'USD','2026-01-01',NULL);
INSERT INTO "budgets" VALUES(6,8,'month',NULL,'USD','2026-10-01',NULL);
INSERT INTO "budgets" VALUES(7,9,'year',300000,'USD','2026-01-01',NULL);
INSERT INTO "budgets" VALUES(8,5,'month',15000,'USD','2026-12-01',NULL);
INSERT INTO "budgets" VALUES(9,15,'month',4000,'USD','2026-01-01',NULL);
CREATE TABLE categories (
    category_id         INTEGER PRIMARY KEY,
    name                TEXT NOT NULL UNIQUE COLLATE NOCASE,
    counts_toward_spend INTEGER NOT NULL CHECK (counts_toward_spend IN (0, 1)),
    archived_at         TEXT
, description TEXT) STRICT;
INSERT INTO "categories" VALUES(1,'groceries',1,NULL,NULL);
INSERT INTO "categories" VALUES(2,'dining',1,NULL,NULL);
INSERT INTO "categories" VALUES(3,'transport',1,NULL,NULL);
INSERT INTO "categories" VALUES(4,'shopping',1,NULL,NULL);
INSERT INTO "categories" VALUES(5,'utilities',1,NULL,NULL);
INSERT INTO "categories" VALUES(6,'housing',1,NULL,NULL);
INSERT INTO "categories" VALUES(7,'health',1,NULL,NULL);
INSERT INTO "categories" VALUES(8,'entertainment',1,NULL,NULL);
INSERT INTO "categories" VALUES(9,'travel',1,NULL,NULL);
INSERT INTO "categories" VALUES(10,'subscriptions',1,NULL,NULL);
INSERT INTO "categories" VALUES(11,'income',0,NULL,NULL);
INSERT INTO "categories" VALUES(12,'transfers',0,NULL,NULL);
INSERT INTO "categories" VALUES(13,'credit-card-payments',0,NULL,NULL);
INSERT INTO "categories" VALUES(14,'uncategorized',1,NULL,NULL);
INSERT INTO "categories" VALUES(15,'Hobbies',1,NULL,NULL);
INSERT INTO "categories" VALUES(16,'old stuff',1,'2026-11-21T12:00:00.000000+00:00',NULL);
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
INSERT INTO "classifications" VALUES(1,'s1',4,'rule',1.0,1,NULL,'2026-11-21T12:00:00.000000+00:00',1);
INSERT INTO "classifications" VALUES(2,'s2',12,'jev',0.91,NULL,'m1','2026-11-21T12:00:00.000000+00:00',1);
INSERT INTO "classifications" VALUES(3,'s3',7,'manual',1.0,NULL,NULL,'2026-11-21T12:00:00.000000+00:00',1);
INSERT INTO "classifications" VALUES(4,'o1',4,'rule',1.0,1,NULL,'2026-11-21T12:00:00.000000+00:00',1);
INSERT INTO "classifications" VALUES(5,'o2',18,'jev',0.8,NULL,'m1','2026-11-21T12:00:00.000000+00:00',1);
INSERT INTO "classifications" VALUES(6,'o3',7,'manual',1.0,NULL,NULL,'2026-11-21T12:00:00.000000+00:00',1);
INSERT INTO "classifications" VALUES(7,'o4',6,'manual',1.0,NULL,NULL,'2026-11-21T12:00:00.000000+00:00',1);
INSERT INTO "classifications" VALUES(8,'n1',4,'rule',1.0,1,NULL,'2026-11-21T12:00:00.000000+00:00',1);
INSERT INTO "classifications" VALUES(9,'n2',4,'jev',0.7,NULL,'m1','2026-11-21T12:00:00.000000+00:00',0);
INSERT INTO "classifications" VALUES(10,'n2',17,'manual',1.0,NULL,NULL,'2026-11-21T12:00:00.000000+00:00',1);
INSERT INTO "classifications" VALUES(11,'n3',16,'jev',0.95,NULL,'m1','2026-11-21T12:00:00.000000+00:00',1);
INSERT INTO "classifications" VALUES(12,'n4',2,'jev',0.88,NULL,'m1','2026-11-21T12:00:00.000000+00:00',1);
INSERT INTO "classifications" VALUES(13,'n5',10,'manual',1.0,NULL,NULL,'2026-11-21T12:00:00.000000+00:00',1);
INSERT INTO "classifications" VALUES(14,'n6',7,'manual',1.0,NULL,NULL,'2026-11-21T12:00:00.000000+00:00',1);
INSERT INTO "classifications" VALUES(15,'n7',4,'jev',0.6,NULL,'m1','2026-11-21T12:00:00.000000+00:00',1);
INSERT INTO "classifications" VALUES(16,'n8',6,'manual',1.0,NULL,NULL,'2026-11-21T12:00:00.000000+00:00',1);
INSERT INTO "classifications" VALUES(17,'n9',NULL,'jev',NULL,NULL,NULL,'2026-11-21T12:00:00.000000+00:00',1);
INSERT INTO "classifications" VALUES(18,'n10',11,'rule',1.0,NULL,NULL,'2026-11-21T12:00:00.000000+00:00',1);
INSERT INTO "classifications" VALUES(19,'n11',8,'jev',0.99,NULL,'m1','2026-11-21T12:00:00.000000+00:00',1);
INSERT INTO "classifications" VALUES(20,'n12',15,'manual',1.0,NULL,NULL,'2026-11-21T12:00:00.000000+00:00',1);
INSERT INTO "classifications" VALUES(21,'p1',2,'jev',0.9,NULL,'m1','2026-11-21T12:00:00.000000+00:00',1);
INSERT INTO "classifications" VALUES(22,'p2',2,'inherited',0.9,NULL,NULL,'2026-11-21T12:00:00.000000+00:00',1);
INSERT INTO "classifications" VALUES(23,'amazon:111-1:B01:1',8,'jev',0.9,NULL,'m1','2026-11-21T12:00:00.000000+00:00',1);
INSERT INTO "classifications" VALUES(24,'c-amzn-1',8,'jev',0.9,NULL,'m1','2026-11-21T12:00:00.000000+00:00',1);
INSERT INTO "classifications" VALUES(25,'amazon:444-4:B06:1',3,'manual',1.0,NULL,NULL,'2026-11-21T12:00:00.000000+00:00',1);
INSERT INTO "classifications" VALUES(26,'c-amzn-4',8,'jev',0.9,NULL,'m1','2026-11-21T12:00:00.000000+00:00',1);
INSERT INTO "classifications" VALUES(27,'pp-1',8,'manual',1.0,NULL,NULL,'2026-11-21T12:00:00.000000+00:00',1);
INSERT INTO "classifications" VALUES(28,'f-1',8,'jev',0.5,NULL,'m1','2026-11-21T12:00:00.000000+00:00',1);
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
INSERT INTO "items" VALUES('item-1','ins_1','First Platypus Bank','ok',NULL,'2026-11-21T12:00:00.000000+00:00','plaid');
INSERT INTO "items" VALUES('item-2','ins_2','Second Bank','login_required','ITEM_LOGIN_REQUIRED','2026-11-21T12:00:00.000000+00:00','plaid');
INSERT INTO "items" VALUES('item-3',NULL,NULL,'removed',NULL,'2026-11-21T12:00:00.000000+00:00','plaid');
INSERT INTO "items" VALUES('amazon',NULL,'Amazon','ok',NULL,'2026-11-21T12:00:00.000000+00:00','amazon');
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
INSERT INTO "rules" VALUES(1,10,'merchant','trader joe','contains',NULL,NULL,'USD',4,'user',1);
INSERT INTO "rules" VALUES(2,20,'name','^UBER\b','regex',NULL,8000,'USD',11,'user',1);
INSERT INTO "rules" VALUES(3,100,'merchant','Blue Bottle','exact',NULL,NULL,'USD',16,'manual_correction',0);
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
INSERT INTO "sent_log" VALUES(1,'budget_threshold','2026-11-01','1','0.5','','sent','2026-11-21T10:00:00.000000+00:00','2026-11-21T10:00:00.000000+00:00');
INSERT INTO "sent_log" VALUES(2,'report-monthly','2026-10-01','','','','sent','2026-11-21T10:00:00.000000+00:00','2026-11-21T10:00:00.000000+00:00');
INSERT INTO "sent_log" VALUES(3,'single_charge','','','','n11','claimed','2026-11-21T10:00:00.000000+00:00',NULL);
CREATE TABLE sync_cursors (
    item_id        TEXT PRIMARY KEY REFERENCES items (item_id),
    cursor         TEXT NOT NULL,
    last_synced_at TEXT NOT NULL
) STRICT;
INSERT INTO "sync_cursors" VALUES('item-1','cursor-abc','2026-11-21T12:00:00.000000+00:00');
CREATE TABLE transaction_categories (
    transaction_category_id INTEGER PRIMARY KEY,
    name                    TEXT NOT NULL UNIQUE COLLATE NOCASE,
    budget_category_id      INTEGER NOT NULL REFERENCES categories (category_id),
    description             TEXT,
    archived_at             TEXT
) STRICT;
INSERT INTO "transaction_categories" VALUES(1,'credit-card-payments',13,NULL,NULL);
INSERT INTO "transaction_categories" VALUES(2,'dining',2,NULL,NULL);
INSERT INTO "transaction_categories" VALUES(3,'entertainment',8,NULL,NULL);
INSERT INTO "transaction_categories" VALUES(4,'groceries',1,NULL,NULL);
INSERT INTO "transaction_categories" VALUES(5,'health',7,NULL,NULL);
INSERT INTO "transaction_categories" VALUES(6,'housing',6,NULL,NULL);
INSERT INTO "transaction_categories" VALUES(7,'income',11,NULL,NULL);
INSERT INTO "transaction_categories" VALUES(8,'shopping',4,NULL,NULL);
INSERT INTO "transaction_categories" VALUES(9,'subscriptions',10,NULL,NULL);
INSERT INTO "transaction_categories" VALUES(10,'transfers',12,NULL,NULL);
INSERT INTO "transaction_categories" VALUES(11,'transport',3,NULL,NULL);
INSERT INTO "transaction_categories" VALUES(12,'travel',9,NULL,NULL);
INSERT INTO "transaction_categories" VALUES(13,'uncategorized',14,NULL,NULL);
INSERT INTO "transaction_categories" VALUES(14,'utilities',5,NULL,NULL);
INSERT INTO "transaction_categories" VALUES(15,'Hobbies',15,NULL,NULL);
INSERT INTO "transaction_categories" VALUES(16,'coffee',2,'Cafes and coffee',NULL);
INSERT INTO "transaction_categories" VALUES(17,'produce',1,NULL,NULL);
INSERT INTO "transaction_categories" VALUES(18,'film',8,NULL,'2026-11-21T12:00:00.000000+00:00');
CREATE TABLE transaction_link_rejections (
    detail_id     TEXT NOT NULL REFERENCES transactions (transaction_id),
    settlement_id TEXT NOT NULL REFERENCES transactions (transaction_id),
    created_at    TEXT NOT NULL,
    PRIMARY KEY (detail_id, settlement_id)
) STRICT;
INSERT INTO "transaction_link_rejections" VALUES('pp-2','f-2','2026-11-21T12:00:00.000000+00:00');
CREATE TABLE transaction_links (
    detail_id     TEXT PRIMARY KEY REFERENCES transactions (transaction_id),
    settlement_id TEXT NOT NULL REFERENCES transactions (transaction_id),
    method        TEXT NOT NULL CHECK (method IN ('auto', 'manual')),
    confidence    REAL,
    created_at    TEXT NOT NULL,
    CHECK (detail_id <> settlement_id)
) STRICT;
INSERT INTO "transaction_links" VALUES('amazon:444-4:B06:1','c-amzn-4','manual',NULL,'2026-11-21T12:00:00.000000+00:00');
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
INSERT INTO "transactions" VALUES('s1','acct-1','s1',NULL,-8410,'USD','2026-09-03',NULL,'2026-09-03','TRADER JOES','Trader Joe''s',NULL,NULL,0,'{}','2026-11-21T12:00:00.000000+00:00','2026-11-21T12:00:00.000000+00:00',NULL);
INSERT INTO "transactions" VALUES('s2','card-1','s2',NULL,-120000,'USD','2026-09-10',NULL,'2026-09-10','DELTA AIR','Delta',NULL,NULL,0,'{}','2026-11-21T12:00:00.000000+00:00','2026-11-21T12:00:00.000000+00:00',NULL);
INSERT INTO "transactions" VALUES('s3','acct-1','s3',NULL,310000,'USD','2026-09-30',NULL,'2026-09-30','PAYROLL','Employer',NULL,NULL,0,'{}','2026-11-21T12:00:00.000000+00:00','2026-11-21T12:00:00.000000+00:00',NULL);
INSERT INTO "transactions" VALUES('o1','acct-1','o1',NULL,-9145,'USD','2026-10-04',NULL,'2026-10-04','TRADER JOES','Trader Joe''s',NULL,NULL,0,'{}','2026-11-21T12:00:00.000000+00:00','2026-11-21T12:00:00.000000+00:00',NULL);
INSERT INTO "transactions" VALUES('o2','card-1','o2',NULL,-4500,'USD','2026-10-12',NULL,'2026-10-12','AMC THEATRES','AMC',NULL,NULL,0,'{}','2026-11-21T12:00:00.000000+00:00','2026-11-21T12:00:00.000000+00:00',NULL);
INSERT INTO "transactions" VALUES('o3','acct-1','o3',NULL,310000,'USD','2026-10-31',NULL,'2026-10-31','PAYROLL','Employer',NULL,NULL,0,'{}','2026-11-21T12:00:00.000000+00:00','2026-11-21T12:00:00.000000+00:00',NULL);
INSERT INTO "transactions" VALUES('o4','acct-1','o4',NULL,-150000,'USD','2026-10-01',NULL,'2026-10-01','RENT',NULL,NULL,NULL,0,'{}','2026-11-21T12:00:00.000000+00:00','2026-11-21T12:00:00.000000+00:00',NULL);
INSERT INTO "transactions" VALUES('n1','acct-1','n1',NULL,-21000,'USD','2026-11-02',NULL,'2026-11-02','TRADER JOES','Trader Joe''s',NULL,NULL,0,'{}','2026-11-21T12:00:00.000000+00:00','2026-11-21T12:00:00.000000+00:00',NULL);
INSERT INTO "transactions" VALUES('n2','card-1','n2',NULL,-13055,'USD','2026-11-09','2026-11-08','2026-11-08','WHOLE FOODS','Whole Foods',NULL,NULL,0,'{}','2026-11-21T12:00:00.000000+00:00','2026-11-21T12:00:00.000000+00:00',NULL);
INSERT INTO "transactions" VALUES('n3','card-1','n3',NULL,-650,'USD','2026-11-17',NULL,'2026-11-17','BLUE BOTTLE','Blue Bottle',NULL,NULL,0,'{}','2026-11-21T12:00:00.000000+00:00','2026-11-21T12:00:00.000000+00:00',NULL);
INSERT INTO "transactions" VALUES('n4','card-1','n4',NULL,-6400,'USD','2026-11-18',NULL,'2026-11-18','NOPA','Nopa',NULL,NULL,0,'{}','2026-11-21T12:00:00.000000+00:00','2026-11-21T12:00:00.000000+00:00',NULL);
INSERT INTO "transactions" VALUES('n5','acct-1','n5',NULL,-50000,'USD','2026-11-03',NULL,'2026-11-03','TRANSFER TO SAVINGS',NULL,NULL,NULL,0,'{}','2026-11-21T12:00:00.000000+00:00','2026-11-21T12:00:00.000000+00:00',NULL);
INSERT INTO "transactions" VALUES('n6','acct-1','n6',NULL,310000,'USD','2026-11-15',NULL,'2026-11-15','PAYROLL','Employer',NULL,NULL,0,'{}','2026-11-21T12:00:00.000000+00:00','2026-11-21T12:00:00.000000+00:00',NULL);
INSERT INTO "transactions" VALUES('n7','card-1','n7',NULL,2500,'USD','2026-11-12',NULL,'2026-11-12','WHOLE FOODS REFUND','Whole Foods',NULL,NULL,0,'{}','2026-11-21T12:00:00.000000+00:00','2026-11-21T12:00:00.000000+00:00',NULL);
INSERT INTO "transactions" VALUES('n8','acct-1','n8',NULL,-150000,'USD','2026-11-01',NULL,'2026-11-01','RENT',NULL,NULL,NULL,0,'{}','2026-11-21T12:00:00.000000+00:00','2026-11-21T12:00:00.000000+00:00',NULL);
INSERT INTO "transactions" VALUES('n9','card-1','n9',NULL,-1999,'USD','2026-11-14',NULL,'2026-11-14','MYSTERY CHARGE',NULL,NULL,NULL,0,'{}','2026-11-21T12:00:00.000000+00:00','2026-11-21T12:00:00.000000+00:00',NULL);
INSERT INTO "transactions" VALUES('n10','card-1','n10',NULL,-3120,'USD','2026-11-19',NULL,'2026-11-19','UBER *TRIP','Uber',NULL,NULL,0,'{}','2026-11-21T12:00:00.000000+00:00','2026-11-21T12:00:00.000000+00:00',NULL);
INSERT INTO "transactions" VALUES('n11','card-1','n11',NULL,-61200,'USD','2026-11-20',NULL,'2026-11-20','BEST BUY','Best Buy',NULL,NULL,0,'{}','2026-11-21T12:00:00.000000+00:00','2026-11-21T12:00:00.000000+00:00',NULL);
INSERT INTO "transactions" VALUES('n12','card-3','n12',NULL,-4200,'USD','2026-11-16',NULL,'2026-11-16','HOBBY SHOP','Hobby Shop',NULL,NULL,0,'{}','2026-11-21T12:00:00.000000+00:00','2026-11-21T12:00:00.000000+00:00',NULL);
INSERT INTO "transactions" VALUES('p1','card-1','p1',NULL,-5800,'USD','2026-11-19',NULL,'2026-11-19','NOPA','Nopa',NULL,NULL,1,'{}','2026-11-21T12:00:00.000000+00:00','2026-11-21T12:00:00.000000+00:00','2026-11-21T12:00:00.000000+00:00');
INSERT INTO "transactions" VALUES('p2','card-1','p1','p1',-6100,'USD','2026-11-21',NULL,'2026-11-21','NOPA','Nopa',NULL,NULL,0,'{}','2026-11-21T12:00:00.000000+00:00','2026-11-21T12:00:00.000000+00:00',NULL);
INSERT INTO "transactions" VALUES('p3','card-1','p3',NULL,-30000,'USD','2026-11-21',NULL,'2026-11-21','APPLE STORE','Apple',NULL,NULL,1,'{}','2026-11-21T12:00:00.000000+00:00','2026-11-21T12:00:00.000000+00:00',NULL);
INSERT INTO "transactions" VALUES('r1','old-1','r1',NULL,-1200,'USD','2026-11-05',NULL,'2026-11-05','OLD SUB','Old Sub',NULL,NULL,0,'{}','2026-11-21T12:00:00.000000+00:00','2026-11-21T12:00:00.000000+00:00',NULL);
INSERT INTO "transactions" VALUES('x1','card-1','x1',NULL,-99900,'USD','2026-11-06',NULL,'2026-11-06','DUPLICATE',NULL,NULL,NULL,0,'{}','2026-11-21T12:00:00.000000+00:00','2026-11-21T12:00:00.000000+00:00','2026-11-21T12:00:00.000000+00:00');
INSERT INTO "transactions" VALUES('amazon:111-1:B01:1','amazon-orders','amazon:111-1:B01:1',NULL,-1800,'USD','2026-11-11',NULL,'2026-11-11','Desk lamp','Amazon',NULL,NULL,0,'{"Order ID": "111-1", "card_last4": "1111"}','2026-11-21T12:00:00.000000+00:00','2026-11-21T12:00:00.000000+00:00',NULL);
INSERT INTO "transactions" VALUES('amazon:111-1:B02:1','amazon-orders','amazon:111-1:B02:1',NULL,-750,'USD','2026-11-11',NULL,'2026-11-11','Bulbs','Amazon',NULL,NULL,0,'{"Order ID": "111-1", "card_last4": "1111"}','2026-11-21T12:00:00.000000+00:00','2026-11-21T12:00:00.000000+00:00',NULL);
INSERT INTO "transactions" VALUES('c-amzn-1','card-1','c-amzn-1',NULL,-2550,'USD','2026-11-10',NULL,'2026-11-10','AMZN Mktp US','Amazon',NULL,NULL,0,'{}','2026-11-21T12:00:00.000000+00:00','2026-11-21T12:00:00.000000+00:00',NULL);
INSERT INTO "transactions" VALUES('amazon:222-2:B03:1','amazon-orders','amazon:222-2:B03:1',NULL,-1000,'USD','2026-11-12',NULL,'2026-11-12','Notebook','Amazon',NULL,NULL,0,'{"Order ID": "222-2", "card_last4": "1111"}','2026-11-21T12:00:00.000000+00:00','2026-11-21T12:00:00.000000+00:00',NULL);
INSERT INTO "transactions" VALUES('amazon:222-2:B04:1','amazon-orders','amazon:222-2:B04:1',NULL,-525,'USD','2026-11-13',NULL,'2026-11-13','Pens','Amazon',NULL,NULL,0,'{"Order ID": "222-2", "card_last4": "1111"}','2026-11-21T12:00:00.000000+00:00','2026-11-21T12:00:00.000000+00:00',NULL);
INSERT INTO "transactions" VALUES('c-amzn-2','card-1','c-amzn-2',NULL,-1525,'USD','2026-11-12',NULL,'2026-11-12','AMAZON.COM','Amazon',NULL,NULL,0,'{}','2026-11-21T12:00:00.000000+00:00','2026-11-21T12:00:00.000000+00:00',NULL);
INSERT INTO "transactions" VALUES('amazon:333-3:B05:1','amazon-orders','amazon:333-3:B05:1',NULL,-4400,'USD','2026-11-14',NULL,'2026-11-14','Headphones','Amazon',NULL,NULL,0,'{"Order ID": "333-3", "card_last4": "1111"}','2026-11-21T12:00:00.000000+00:00','2026-11-21T12:00:00.000000+00:00',NULL);
INSERT INTO "transactions" VALUES('c-amzn-3','card-1','c-amzn-3',NULL,-1299,'USD','2026-11-15',NULL,'2026-11-15','AMZN Digital','Amazon',NULL,NULL,0,'{}','2026-11-21T12:00:00.000000+00:00','2026-11-21T12:00:00.000000+00:00',NULL);
INSERT INTO "transactions" VALUES('amazon:refund:111-1:2026-11-18:1','amazon-orders','amazon:refund:111-1:2026-11-18:1',NULL,750,'USD','2026-11-18',NULL,'2026-11-18','Refund: Bulbs','Amazon',NULL,NULL,0,'{"Order ID": "111-1"}','2026-11-21T12:00:00.000000+00:00','2026-11-21T12:00:00.000000+00:00',NULL);
INSERT INTO "transactions" VALUES('c-amzn-r','card-1','c-amzn-r',NULL,750,'USD','2026-11-20',NULL,'2026-11-20','AMAZON REFUND','Amazon',NULL,NULL,0,'{}','2026-11-21T12:00:00.000000+00:00','2026-11-21T12:00:00.000000+00:00',NULL);
INSERT INTO "transactions" VALUES('amazon:444-4:B06:1','amazon-orders','amazon:444-4:B06:1',NULL,-3300,'USD','2026-11-04',NULL,'2026-11-04','Book','Amazon',NULL,NULL,0,'{"Order ID": "444-4", "card_last4": "1111"}','2026-11-21T12:00:00.000000+00:00','2026-11-21T12:00:00.000000+00:00',NULL);
INSERT INTO "transactions" VALUES('c-amzn-4','card-1','c-amzn-4',NULL,-3300,'USD','2026-11-03',NULL,'2026-11-03','AMAZON','Amazon',NULL,NULL,0,'{}','2026-11-21T12:00:00.000000+00:00','2026-11-21T12:00:00.000000+00:00',NULL);
INSERT INTO "transactions" VALUES('pp-1','paypal-1','pp-1',NULL,-2335,'USD','2026-11-17',NULL,'2026-11-17','Payment to ETSY','Etsy',NULL,NULL,0,'{}','2026-11-21T12:00:00.000000+00:00','2026-11-21T12:00:00.000000+00:00',NULL);
INSERT INTO "transactions" VALUES('f-1','card-1','f-1',NULL,-2335,'USD','2026-11-18',NULL,'2026-11-18','PAYPAL *ETSY',NULL,NULL,NULL,0,'{}','2026-11-21T12:00:00.000000+00:00','2026-11-21T12:00:00.000000+00:00',NULL);
INSERT INTO "transactions" VALUES('pp-2','paypal-1','pp-2',NULL,-999,'USD','2026-11-07',NULL,'2026-11-07','Payment to Valve','Valve',NULL,NULL,0,'{}','2026-11-21T12:00:00.000000+00:00','2026-11-21T12:00:00.000000+00:00',NULL);
INSERT INTO "transactions" VALUES('f-2','card-1','f-2',NULL,-999,'USD','2026-11-08',NULL,'2026-11-08','PAYPAL *VALVE',NULL,NULL,NULL,0,'{}','2026-11-21T12:00:00.000000+00:00','2026-11-21T12:00:00.000000+00:00',NULL);
INSERT INTO "transactions" VALUES('pp-3','paypal-1','pp-3',NULL,-1400,'USD','2026-11-09',NULL,'2026-11-09','Payment to Shop','Shop',NULL,NULL,0,'{}','2026-11-21T12:00:00.000000+00:00','2026-11-21T12:00:00.000000+00:00',NULL);
INSERT INTO "transactions" VALUES('f-3a','acct-1','f-3a',NULL,-1400,'USD','2026-11-10',NULL,'2026-11-10','SHOP',NULL,NULL,NULL,0,'{}','2026-11-21T12:00:00.000000+00:00','2026-11-21T12:00:00.000000+00:00',NULL);
INSERT INTO "transactions" VALUES('f-3b','card-3','f-3b',NULL,-1400,'USD','2026-11-10',NULL,'2026-11-10','SHOP',NULL,NULL,NULL,0,'{}','2026-11-21T12:00:00.000000+00:00','2026-11-21T12:00:00.000000+00:00',NULL);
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
CREATE INDEX classifications_transaction ON classifications (transaction_id);
CREATE UNIQUE INDEX classifications_one_current
    ON classifications (transaction_id) WHERE is_current = 1;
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
COMMIT;
PRAGMA user_version = 9;

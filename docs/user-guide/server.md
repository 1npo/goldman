# Run the goldman server

How to keep the server running and get real-time updates. Back to the [user guide](index.md).

## Contents

- [Running on a server](#running-on-a-server)
  - [Run it with systemd](#run-it-with-systemd)
  - [A binary outside /usr/bin](#a-binary-outside-usrbin)
  - [Schedules](#schedules)
  - [See and change the schedule](#see-and-change-the-schedule)
  - [See what ran](#see-what-ran)
  - [Day to day](#day-to-day)
  - [Check the setup](#check-the-setup)
  - [Back up the database](#back-up-the-database)
  - [On Windows](#on-windows)
- [Real-time updates](#real-time-updates)
  - [How it works](#how-it-works)
  - [Set up webhooks](#set-up-webhooks)
  - [Check that webhooks arrive](#check-that-webhooks-arrive)
  - [Turn on the webhook loop](#turn-on-the-webhook-loop)
  - [What the server does with each webhook](#what-the-server-does-with-each-webhook)
  - [Latency](#latency)

## Running on a server

`goldman server` runs the API, the scheduled jobs, and the webhook loop in one process. On Linux, run it as a systemd user service, which needs no root once goldman is installed.

### Run it with systemd

1. [Set up the server](index.md#set-up-the-server): `config.toml` with `[secrets]`, and the secrets in `pass`, one entry each, with the secret on the first line:

   | Entry | `[secrets]` key | Used for |
   |---|---|---|
   | `plaid/client_id` | `plaid-client-id` | syncing and linking |
   | `plaid/secret` (or `plaid/secret_sandbox`) | `plaid-secret` | syncing and linking |
   | `typesafe-api` | `typesafe-api-key` | decision model classification (Jev) |
   | `proton-bridge-smtp` | `smtp-password` | reports and alerts |
   | `gcp/home-key.json` | `gcp-home-key` | the webhook loop |
   | `goldman/token.json` | none: `token_entry`, which goldman writes itself | syncing and linking |

2. Unlock the store once after each boot: `encamp secrets unlock`. The unit runs with `PASSWORD_STORE_GPG_OPTS=--pinentry-mode=error`, so a locked store makes a job fail at once instead of waiting for a passphrase; the job tries again later (see [Schedules](#schedules)).
3. Enable and start the unit, and let your user services run while you are logged out:

   ```sh
   systemctl --user daemon-reload
   systemctl --user enable --now goldman-server
   loginctl enable-linger "$USER"
   systemctl --user status goldman-server   # active (running)
   ```

   The `.deb` installs the unit as `/usr/lib/systemd/user/goldman-server.service`. For a cargo or archive install, get [`deploy/goldman-server.service`](../../deploy/goldman-server.service) from the repository, copy it to `~/.config/systemd/user/`, and point it at your binary (see [A binary outside /usr/bin](#a-binary-outside-usrbin)).

The unit starts at boot (with linger on) and restarts 30 seconds after a failure, waiting longer after each failure in a row, up to 15 minutes. On stop it finishes the sync in progress and hands held webhooks back, which can take up to a minute.

The unit lets goldman write only to `~/.local/share/goldman` (the database, certificate, device tokens, job history, and log), `~/.config/goldman` (`config.toml`, which `goldman schedule set` edits), `~/.password-store/goldman` (the token entry), and the runtime directory (the token lock). If your database, `token_entry`, or password store live elsewhere, add them with `ReadWritePaths=` in a drop-in.

`goldman link` is interactive, so run it yourself, on a client. The server sees a new Item at its next sync; nothing needs restarting.

After upgrading goldman, or changing `config.toml`, restart the server: `systemctl --user restart goldman-server`.

### A binary outside /usr/bin

The unit runs `/usr/bin/goldman server`, where the `.deb` puts it. For a cargo or archive install, override that with a drop-in:

```sh
systemctl --user edit goldman-server
```

In the editor, add:

```ini
[Service]
ExecStart=
ExecStart=%h/.cargo/bin/goldman server
```

The empty `ExecStart=` clears the unit's own; `%h` is your home directory. Use the path of your binary, such as `%h/.local/bin/goldman`. The same drop-in can set `Environment=GOLDMAN_LOG_LEVEL=INFO` to log every webhook and sync. Save, then `systemctl --user restart goldman-server`.

### Schedules

The server runs these jobs itself. Set the times with [`goldman schedule`](#see-and-change-the-schedule) from any client, or in `[schedule]` in the server's `config.toml` (see [Schedule keys](config-keys.md#schedule-keys)):

| Job | Runs by default | What it does |
|---|---|---|
| `sync` | every 4 hours at :15 (00:15, 04:15, ... 20:15) | Syncs every Item, categorizes, checks alerts. |
| `refresh` | every day, 06:45 | With `plaid.refresh_enabled = true`, asks Plaid to refresh, waits two minutes, and syncs (billed; see [How often new transactions arrive](recipes.md#how-often-new-transactions-arrive)). Otherwise does nothing. |
| `report-daily` | every day, 07:00 | Sends yesterday's report. |
| `report-weekly` | Monday, 07:05 (any day you choose) | Sends last week's report. |
| `report-monthly` | the 1st, 07:10 | Sends last month's report. |
| `report-quarterly` | 1 Jan, Apr, Jul, Oct, 07:15 | Sends last quarter's report. |
| `report-annual` | 1 Jan, 07:20 | Sends last year's report. |
| `backup` | every day, 03:30 | Backs up the server's active database (see [Back up the database](#back-up-the-database)). |

Times are in the server's `timezone`. The server runs one job at a time. A run missed while the server was down is **not** made up: the job next runs at its next scheduled time. To send a report the server missed, run it by hand, for example `goldman report daily --period-of 2026-11-21`. Reports are sent once per period, so a report sent by hand is never sent again by the schedule.

A job that fails in a way that may pass (a locked password store, a token store that can't be read, Plaid briefly down) is tried again after 1 minute, then 2, 4, and so on up to every 30 minutes, until its next scheduled time.

### See and change the schedule

```sh
goldman schedule
```

```text
KEY               VALUE                NEXT RUN
sync-every-hours  4 (default)          2026-12-16 16:15
sync-minute       15 (default)         2026-12-16 16:15
refresh           06:45 (default)      2026-12-17 06:45
report-daily      07:00 (default)      2026-12-17 07:00
report-weekly     mon 07:05 (default)  2026-12-21 07:05
...
```

```sh
goldman schedule set report-weekly "sun 18:00"   # the weekly report on Sunday evenings
goldman schedule set backup off                  # no backups
goldman schedule reset backup                    # back to the default, 03:30
```

```text
schedule.report-weekly = sun 18:00 (next 2026-12-20 18:00)
```

The server checks the value, writes it to `[schedule]` in its `config.toml` (keeping the rest of the file and its comments), and uses it at once, with no restart. A bad value is refused and changes nothing. A job whose time changed next runs at its new time.

### See what ran

```sh
goldman jobs                 # the 20 newest runs, newest first
goldman jobs --limit 100
```

```text
STARTED           JOB           STATUS  TOOK  MESSAGE
2026-12-16 12:15  sync          ok       4 s  First Platypus Bank: +3 ~0 -0
2026-12-16 07:00  report-daily  failed   1 s  SMTP: connection refused
2026-12-16 03:30  backup        ok       0 s  Backed up goldman.db
```

`STATUS` is `ok`, `failed`, or `retrying` (failed, and will be tried again). The server keeps the newest 500 runs in `jobs.json` in its data directory, so they survive a restart.

### Day to day

```sh
systemctl --user status goldman-server         # running, and since when
goldman jobs                                   # what the scheduled jobs did
goldman logs                                   # the server's log, from any client
goldman logs --level warning --limit 200       # only what went wrong
goldman sync                                   # sync now, from any client
goldman doctor                                 # check the setup
```

The server logs at `INFO` by default: each job as it starts and ends, each webhook, sync, and email, and what goes wrong. It writes the log to stderr, which systemd sends to the journal (`journalctl --user -u goldman-server -f` follows it), and keeps it in `logs/server.jsonl` in its data directory for [`goldman logs`](commands.md#goldman-logs):

```text
2026-12-16 07:00:00  INFO     Job report-daily started
2026-12-16 07:00:01  ERROR    Job report-daily failed: SMTP: connection refused
```

The kept log moves to `server.1.jsonl` at 4 MiB, replacing the older one, so it holds the newest 4 to 8 MiB. To log less or more, start the server with `--log-level` (see [`goldman`](commands.md#goldman)) or set `GOLDMAN_LOG_LEVEL` for the service (see [A binary outside /usr/bin](#a-binary-outside-usrbin) for how to edit the unit). `goldman logs` shows only what the server logged.

Logs never contain secrets: any secret goldman has loaded is replaced by `***`. To check that no access token reached the journal, this prints nothing:

```sh
journalctl --user -u goldman-server | grep -E 'access-(sandbox|production)'
```

### Check the setup

`goldman doctor` asks the server to check everything it relies on, then checks the client's connection, and prints one line per check (`OK`, `WARN`, `FAIL`, or `SKIP`). It exits 1 if any check fails. The server resolves its secrets as its jobs do, so the check shows what the running server can use:

```sh
goldman doctor
```

See [`goldman doctor`](commands.md#goldman-doctor) for the checks.

### Back up the database

The server's `backup` job runs every day at 03:30. It copies the database of the server's Plaid environment with SQLite's online backup, which is safe while goldman runs, and keeps the newest 14 copies in `backups/` beside the database. It needs no secrets. `goldman db backup` does the same for both databases at once.

To keep a copy off the server, download one from a client:

```sh
goldman db backup --download ~/goldman-copy.db
```

The access tokens are not in the database; they live in the `pass` entry `goldman/token.json`, which your password-store backup covers. The device tokens (`devices.json`) and the server's certificate are in the data directory; if you lose them, add new device tokens and run `goldman connect` on every client again.

### On Windows

goldman has no Windows service support. Some ways to run the server on Windows:

- Run `goldman server` in a terminal window and leave it open.
- Start it at logon with Task Scheduler, for example: `schtasks /Create /TN goldman-server /SC ONLOGON /TR "\"C:\Tools\goldman\goldman.exe\" server"` (use your path to `goldman.exe`).

Allow `goldman.exe` through Windows Defender Firewall on port 24443 so clients can reach it.

On Windows, `config.toml`, `client-token`, the databases, the certificate, the device tokens, and the lock files all live in `%APPDATA%\goldman`. The token store and `[secrets]` entries need [Gpg4win](https://www.gpg4win.org/) (`gpg` on the `PATH`) and a `pass`-style store, by default `%USERPROFILE%\.password-store` (or `PASSWORD_STORE_DIR`).

## Real-time updates

Instead of waiting for the next scheduled sync, the server can react when Plaid announces new transactions: its webhook loop syncs an Item as soon as its webhook arrives. This needs a small Google Cloud setup. The scheduled sync keeps running too; it catches anything a webhook missed.

### How it works

```text
Plaid ──webhook──▶ relay (Cloud Run) ──▶ Pub/Sub goldman-plaid ──pull──▶ goldman server
```

Plaid sends a webhook to the relay when an Item has new transactions (`TRANSACTIONS/SYNC_UPDATES_AVAILABLE`) or needs attention (`ITEM/ERROR`, `ITEM/PENDING_EXPIRATION`). The relay checks Plaid's signature on every request and rejects anything not signed by Plaid. It queues each verified webhook in the Pub/Sub subscription `goldman-plaid`, which keeps it for 7 days. A webhook says only that something changed; it has no transaction data or tokens in it. The server pulls the queue, syncs the Item (then categorizes and checks alerts, as `goldman sync` does), and only then removes the webhook from the queue. If the server stops or a sync fails, the webhook stays queued and is handled later.

Webhooks don't make Plaid see a purchase sooner. Plaid still checks each bank 1 to 4 times a day (see [How often new transactions arrive](recipes.md#how-often-new-transactions-arrive)). They let goldman sync within seconds of Plaid seeing a purchase, instead of at the next scheduled sync.

### Set up webhooks

1. Create the Google Cloud resources and deploy the relay, as in the developer guide's [GCP infrastructure](../developer-guide/gcp-infrastructure.md). That ends with the relay's URL and a service-account key in `pass` at `gcp/home-key.json`.
2. Set the relay URL in the server's `config.toml`, and restart the server:

   ```toml
   [plaid]
   webhook_url = "https://goldman-relay-532034962511.us-east1.run.app"
   ```

   Items you link from now on get this webhook automatically.
3. Point the Items you already linked at it:

   ```sh
   goldman items set-webhook --all
   # First Platypus Bank (nzV9VmlMMEfERonqeKzgSGDNgXvvn7U8ZK6wJ): webhook set
   # Updated webhook for 1 Item to https://goldman-relay-532034962511.us-east1.run.app
   ```

   Run it again after switching the server to the other Plaid environment, and whenever `webhook_url` changes. One relay serves one Plaid environment; see [GCP infrastructure](../developer-guide/gcp-infrastructure.md) for switching it to production.

### Check that webhooks arrive

In the sandbox, ask Plaid to send a test webhook, then look at the queue:

```sh
goldman items fire-webhook nzV9VmlMMEfERonqeKzgSGDNgXvvn7U8ZK6wJ
# Plaid fired TRANSACTIONS/SYNC_UPDATES_AVAILABLE for First Platypus Bank (nzV9VmlMMEfERonqeKzgSGDNgXvvn7U8ZK6wJ)
gcloud pubsub subscriptions pull goldman-plaid --auto-ack --limit 5 --project goldman-1npo \
  --format='table(message.messageId,message.attributes)'
# MESSAGE_ID         ATTRIBUTES
# 23572933700609704  environment=sandbox
#                    item_id=nzV9VmlMMEfERonqeKzgSGDNgXvvn7U8ZK6wJ
#                    webhook_code=SYNC_UPDATES_AVAILABLE
#                    webhook_type=TRANSACTIONS
```

`set-webhook` also makes Plaid send `ITEM/WEBHOOK_UPDATE_ACKNOWLEDGED` to the new URL, so that message shows up in the queue too. `--auto-ack` removes the messages you pulled; leave it off to only look. While the server's webhook loop runs, it takes the messages first, so this check is for before you turn it on. A request that isn't from Plaid gets `401`:

```sh
curl -s -o /dev/null -w '%{http_code}\n' -X POST https://goldman-relay-532034962511.us-east1.run.app -d '{}'
# 401
```

### Turn on the webhook loop

The webhook loop is part of `goldman server` and always runs. It needs Google Cloud credentials: the `gcp-home-key` secret (the whole service-account JSON, whose `project_id` names the project), else [Application Default Credentials](https://cloud.google.com/docs/authentication/application-default-credentials). Give the server the key and restart it:

```toml
[secrets]
gcp-home-key = "pass:gcp/home-key.json"
```

`config.toml` needs no other Google Cloud settings. `goldman doctor` shows a `pubsub` check that passes once the subscription can be pulled.

Until the server has credentials (or while its password store is locked), the loop logs a warning, such as `No Google Cloud credentials. ...; pulling again in 60 s`, and tries again every minute; the API and the scheduled jobs carry on. If the machine has Application Default Credentials from `gcloud` for another purpose, the server uses them, so make sure they can't pull a subscription you don't mean it to.

Clients are told too. After 3 failed pulls in a row, or if the loop stops for good, every command on every client prints the reason on stderr after its output, until a pull works again (or, for a stopped loop, until the server restarts):

```text
warning: the server cannot pull webhooks from Pub/Sub (3 failures since 2026-12-16T07:00:00Z): No Google Cloud credentials. ...
```

`goldman doctor` shows the same in its `webhook loop` check, and `goldman logs` shows each failure.

The webhooks, syncs, and acknowledgements are logged at `INFO`, which `goldman server` logs by default. See them from any client with [`goldman logs`](commands.md#goldman-logs).

The server reads the linked Items from the token entry on every sync, so an Item you link while it runs is picked up without a restart. It uses only webhooks of its own Plaid environment and removes others from the queue unused. When it stops, it finishes a sync in progress and leaves any webhooks it hasn't synced in the queue.

### What the server does with each webhook

| Webhook | What happens |
|---|---|
| `TRANSACTIONS/*` (`SYNC_UPDATES_AVAILABLE`, and the older `DEFAULT_UPDATE`, `INITIAL_UPDATE`, `HISTORICAL_UPDATE`) | The Item is synced once it has been quiet for `pubsub.debounce_seconds` (15), or `pubsub.max_wait_seconds` (60) after its first webhook if more keep coming. One sync covers every webhook for the Item. |
| `ITEM/ERROR` with `ITEM_LOGIN_REQUIRED` | The Item is marked as needing a new login, and you get one email: `<bank> needs you to log in again`. |
| `ITEM/PENDING_EXPIRATION`, `ITEM/PENDING_DISCONNECT` | The Item is marked as disconnecting soon, and you get one email: `<bank> will disconnect soon`. Renew it with Fix login. |
| `ITEM/LOGIN_REPAIRED` | The Item is marked OK again. A successful sync does the same. |
| `ITEM/WEBHOOK_UPDATE_ACKNOWLEDGED` | Logged (Plaid confirming `set-webhook`). |
| Other `ITEM` webhooks (other errors, revoked access, new accounts available) | Logged as a warning, with what to do. |
| Anything else, or a webhook for an Item not linked in this environment | Logged and dropped. |

Status emails go out once per Item, status, and day, and only when the status changes. If email isn't configured, the status is still recorded and a warning is logged. If sending fails (the mail server is down), the status is still recorded and the email is tried again after 1 minute, then 2, 4, 8, 16, and 32 minutes: 7 tries over about an hour. After the last it is dropped, with an error in the log. The retries are kept in memory, so a restart drops them.

When a sync fails (Plaid is down, the password store is locked), the server keeps the Item's webhooks and tries again after 1 minute, then 2, 4, and so on up to every 30 minutes, until a sync succeeds.

With no webhook for 6 hours, the loop syncs every Item anyway.

### Latency

A webhook reaches the server within a few seconds of Plaid sending it, and the sync starts 15 seconds later (`pubsub.debounce_seconds`). The wait that matters is earlier: Plaid only sees a purchase when it next polls the bank, 1 to 4 times a day (see [How often new transactions arrive](recipes.md#how-often-new-transactions-arrive)).

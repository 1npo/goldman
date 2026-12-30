# Running on a server

Part of the [goldman user guide](../USER_GUIDE.md).

- [Run it with systemd](#run-it-with-systemd)
- [A binary outside /usr/bin](#a-binary-outside-usrbin)
- [Schedules](#schedules)
- [See and change the schedule](#see-and-change-the-schedule)
- [See what ran](#see-what-ran)
- [Day to day](#day-to-day)
- [Check the setup](#check-the-setup)
- [Back up the database](#back-up-the-database)
- [On Windows](#on-windows)

`goldman server` runs the API, the scheduled jobs, and the webhook loop in one process. On Linux, run it as a systemd user service, which needs no root once goldman is installed.

## Run it with systemd

1. [Set up the server](server-and-clients.md#set-up-the-server): `config.toml` with `[secrets]`, and the secrets in `pass`, one entry each, with the secret on the first line:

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

The unit lets goldman write only to these places:

| Path | Holds |
|---|---|
| `~/.local/share/goldman` | The database, certificate, device tokens, job history, and log |
| `~/.config/goldman` | `config.toml`, which `goldman schedule set` edits |
| `~/.password-store/goldman` | The token entry |
| The runtime directory | The token lock |

If your database, `token_entry`, or password store live elsewhere, add them with `ReadWritePaths=` in a drop-in.

`goldman link` is interactive, so run it yourself, on a client. The server sees a new Item at its next sync; nothing needs restarting.

After upgrading goldman, or changing `config.toml`, restart the server: `systemctl --user restart goldman-server`.

## A binary outside /usr/bin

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

## Schedules

The server runs these jobs itself. Set the times with [`goldman schedule`](#see-and-change-the-schedule) from any client, or in `[schedule]` in the server's `config.toml` (see [Schedule keys](configuration.md#schedule-keys)):

| Job | Runs by default | What it does |
|---|---|---|
| `sync` | every 4 hours at :15 (00:15, 04:15, ... 20:15) | Syncs every Item, categorizes, checks alerts. |
| `refresh` | every day, 06:45 | With `plaid.refresh_enabled = true`, asks Plaid to refresh, waits two minutes, and syncs (billed; see [How often new transactions arrive](syncing.md#how-often-new-transactions-arrive)). Otherwise does nothing. |
| `report-daily` | every day, 07:00 | Sends yesterday's report. |
| `report-weekly` | Monday, 07:05 (any day you choose) | Sends last week's report. |
| `report-monthly` | the 1st, 07:10 | Sends last month's report. |
| `report-quarterly` | 1 Jan, Apr, Jul, Oct, 07:15 | Sends last quarter's report. |
| `report-annual` | 1 Jan, 07:20 | Sends last year's report. |
| `backup` | every day, 03:30 | Backs up the server's active database (see [Back up the database](#back-up-the-database)). |

Times are in the server's `timezone`. The server runs one job at a time.

A run missed while the server was down is **not** made up: the job next runs at its next scheduled time. To send a report the server missed, run it by hand, for example `goldman report daily --period-of 2026-11-21`. Reports are sent once per period, so a report sent by hand is never sent again by the schedule.

A job that fails in a way that may pass (a locked password store, a token store that can't be read, Plaid briefly down) is tried again after 1 minute, then 2, 4, and so on up to every 30 minutes, until its next scheduled time.

## See and change the schedule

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

## See what ran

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

## Day to day

```sh
systemctl --user status goldman-server         # running, and since when
goldman jobs                                   # what the scheduled jobs did
goldman logs                                   # the server's log, from any client
goldman logs --level warning --limit 200       # only what went wrong
goldman sync                                   # sync now, from any client
goldman doctor                                 # check the setup
```

The server logs at `INFO` by default: each job as it starts and ends, each webhook, sync, and email, and what goes wrong. It writes the log to stderr, which systemd sends to the journal (`journalctl --user -u goldman-server -f` follows it), and keeps it in `logs/server.jsonl` in its data directory for [`goldman logs`](reference.md#goldman-logs):

```text
2026-12-16 07:00:00  INFO     Job report-daily started
2026-12-16 07:00:01  ERROR    Job report-daily failed: SMTP: connection refused
```

The kept log moves to `server.1.jsonl` at 4 MiB, replacing the older one, so it holds the newest 4 to 8 MiB. To log less or more, start the server with `--log-level` (see [`goldman`](reference.md#goldman)) or set `GOLDMAN_LOG_LEVEL` for the service (see [A binary outside /usr/bin](#a-binary-outside-usrbin) for how to edit the unit). `goldman logs` shows only what the server logged.

Logs never contain secrets: any secret goldman has loaded is replaced by `***`. To check that no access token reached the journal, this prints nothing:

```sh
journalctl --user -u goldman-server | grep -E 'access-(sandbox|production)'
```

## Check the setup

`goldman doctor` asks the server to check everything it relies on, then checks the client's connection, and prints one line per check (`OK`, `WARN`, `FAIL`, or `SKIP`). It exits 1 if any check fails. The server resolves its secrets as its jobs do, so the check shows what the running server can use:

```sh
goldman doctor
```

See [`goldman doctor`](reference.md#goldman-doctor) for the checks.

## Back up the database

The server's `backup` job runs every day at 03:30. It copies the database of the server's Plaid environment with SQLite's online backup, which is safe while goldman runs, and keeps the newest 14 copies in `backups/` beside the database. It needs no secrets. `goldman db backup` does the same for both databases at once.

Before a new version of goldman changes how the database is laid out, it first copies the database to `backups/pre-vN-goldman.db`, where N is the new schema version (`pre-v12-goldman.db`). The nightly job never deletes these copies.

If the copy can't be written, or any step of the upgrade fails, the database is left as it was and the server doesn't start, so you can fix the cause and start it again.

To go back to the version you had:

1. Stop the server.
2. Put that copy in place of `goldman.db`.
3. Delete `goldman.db-wal` and `goldman.db-shm` if they are there.
4. Install the old version.

Anything newer than the copy is lost.

To keep a copy off the server, download one from a client:

```sh
goldman db backup --download ~/goldman-copy.db
```

- **Access tokens** are not in the database. They live in the `pass` entry `goldman/token.json`, which your password-store backup covers.
- **Device tokens and the certificate:** `devices.json` and the server's certificate are in the data directory. If you lose them, add new device tokens and run `goldman connect` on every client again.
- **Half a certificate:** the server doesn't start with only one of `server-cert.pem` and `server-key.pem`. Delete the other, and it makes a new pair.

`backups/` and the copies in it are readable by you only. A `backups/` folder that an earlier version made keeps its permissions; on Linux, run `chmod 700` on the `backups/` folder beside your database. With the database in its default place:

```sh
chmod 700 ~/.local/share/goldman/backups
```

## On Windows

goldman has no Windows service support. Some ways to run the server on Windows:

- Run `goldman server` in a terminal window and leave it open.
- Start it at logon with Task Scheduler, for example: `schtasks /Create /TN goldman-server /SC ONLOGON /TR "\"C:\Tools\goldman\goldman.exe\" server"` (use your path to `goldman.exe`).

Allow `goldman.exe` through Windows Defender Firewall on port 24443 so clients can reach it.

On Windows, `config.toml`, `client-token`, the databases, the certificate, the device tokens, and the lock files all live in `%APPDATA%\goldman`. The token store and `[secrets]` entries need [Gpg4win](https://www.gpg4win.org/) (`gpg` on the `PATH`) and a `pass`-style store, by default `%USERPROFILE%\.password-store` (or `PASSWORD_STORE_DIR`).

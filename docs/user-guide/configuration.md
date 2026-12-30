# Configuration and secrets

Part of the [goldman user guide](../USER_GUIDE.md).

## Configuration

goldman runs with no config file at all: every key has a default. Create `config.toml` only for what you want to change. The server reads the whole file; a client uses `[client]`, `[link]`, and `timezone` (for the times `goldman alerts list` prints). A machine that is both has one file with both.

The keys are listed in [Config keys](#config-keys) and [Schedule keys](#schedule-keys).

### Where settings come from

The config file is the first of these that is given:

1. `--config PATH`
2. `$GOLDMAN_CONFIG`
3. `$XDG_CONFIG_HOME/goldman/config.toml`, which is `~/.config/goldman/config.toml` unless `XDG_CONFIG_HOME` is set (on Windows, `%APPDATA%\goldman\config.toml`)

A missing config file is not an error, even one named with `--config`: goldman uses the defaults.

For each setting, the first match wins:

1. An environment variable override, for the few keys that have one (see [Environment variables](reference.md#environment-variables)).
2. The config file.
3. The built-in default.

Paths in the config file may start with `~`. Relative paths are relative to the config file's directory. Relative paths in environment variables are relative to the current directory.

goldman checks the whole file when it starts:

- Unknown keys, wrong types, and out-of-range values are errors, and goldman lists every problem at once (see [Troubleshooting](../USER_GUIDE.md#troubleshooting)).
- `[schedule]` is checked when the server starts.
- A key that is no longer used (`plaid.redirect_uri`) is accepted with a warning.

The server reads the file only when it starts: restart it after a change.

### Files

| File | Where (Linux) | Holds |
|---|---|---|
| `config.toml` | `~/.config/goldman/` | Settings, on server and clients. |
| `client-token` | beside `config.toml` | This machine's device token, readable only by you. Written by `goldman connect` and the app's Connect screen; deleted by Disconnect. |
| `client-about.json` | beside `config.toml` | What the server said about that token: the device's name and the server's version, with a hash of the token. Used to word the commands that revoke it. Safe to delete. |
| `keybindings.toml` | beside `config.toml` | The [desktop app's shortcuts](desktop-app.md#change-a-shortcut) that differ from the defaults. |
| `goldman.db`, `goldman-sandbox.db` | `~/.local/share/goldman/` (or `database`) | The databases, on the server. |
| `backups/` | beside the database | The server's database backups, and the copies made before an upgrade (`pre-vN-...`). |
| `server-cert.pem`, `server-key.pem` | `~/.local/share/goldman/` | The server's certificate and key, made on first start. Delete both to make a new certificate; then run `goldman connect` on every client. With only one of them, or a damaged one, the server doesn't start. |
| `devices.json` | `~/.local/share/goldman/` | The device names and token hashes, on the server. |
| `jobs.json` | `~/.local/share/goldman/` | The newest 500 scheduled job runs, on the server (see [See what ran](running-on-a-server.md#see-what-ran)). |
| `logs/server.jsonl`, `logs/server.1.jsonl` | `~/.local/share/goldman/` | The server's log, one JSON object per line (see [Day to day](running-on-a-server.md#day-to-day)). |
| `goldman/token.json.gpg` | `~/.password-store/` | The Plaid access tokens (see [Where tokens are stored](linking-accounts.md#where-tokens-are-stored)). |

`~/.local/share` is `$XDG_DATA_HOME` when that is set. On Windows, everything goldman writes itself is in `%APPDATA%\goldman` (see [On Windows](running-on-a-server.md#on-windows)).

### Example config.toml

Every key is optional. The values shown are the defaults unless the comment says otherwise.

```toml
timezone = "America/New_York"   # default: the system time zone ($TZ, else /etc/localtime, else UTC)
week_start = "monday"           # first day of a budget week: monday ... sunday
database = "~/.local/share/goldman/goldman.db"
token_entry = "goldman/token.json"   # pass entry holding access tokens

[plaid]
environment = "sandbox"              # or "production"
country_codes = ["US"]
days_requested = 730                 # history to request when linking (1-730); fixed per Item at link time
webhook_url = ""                     # https:// URL Plaid posts webhooks to
refresh_enabled = false              # allow on-demand refresh (a separately billed Plaid add-on)

[link]
port = 8765                          # port of the local account-linking page

[alerts]
thresholds = [0.5, 0.8, 1.0]         # alert at 50%, 80%, and 100% of a budget
single_charge_over = "250.00"        # alert on any single charge above this; a quoted string

[alerts.category_limits]             # optional per-category limits, by category name
groceries = "400.00"

[email]
host = "192.168.1.10"                # default: unset
port = 1025
starttls = true
ca_file = "~/.config/goldman/bridge-cert.pem"   # default: unset (system CAs)
username = "you@example.com"         # default: unset
from = "you@example.com"             # default: unset
to = ["you@example.com"]             # default: []

[pubsub]
subscription = "goldman-plaid"
debounce_seconds = 15
max_wait_seconds = 60

[secrets]                            # default: none; pass entries, never values
plaid-client-id = "pass:plaid/client_id"
plaid-secret = "pass:plaid/secret_sandbox"

[server]
bind = "0.0.0.0"                     # address goldman server listens on
port = 24443

[schedule]                           # see Schedule keys
sync-every-hours = 4
sync-minute = 15
refresh = "06:45"
report-daily = "07:00"
report-weekly = "07:05"
report-monthly = "07:10"
report-quarterly = "07:15"
report-annual = "07:20"
backup = "03:30"

[client]                             # written by goldman connect
url = "https://myserver:24443"       # default: unset
fingerprint = "3f9c0a..."            # default: unset
theme = "system"                     # the desktop app: "system", "day", "dusk", "night", or "auto"
auto_day_from = "07:00"              # with theme = "auto": day from here (local time, HH:MM)
auto_dusk_from = "18:00"             # dusk from here
auto_night_from = "21:00"            # night from here, until auto_day_from
```

### Checking your configuration

```sh
goldman config show
```

On a machine that isn't connected, it prints this machine's configuration. Output with no config file (paths shortened):

```text
# Config file: /home/you/.config/goldman/config.toml (not found; defaults)

timezone = "America/New_York"
week_start = "monday"
database = "/home/you/.local/share/goldman/goldman.db"
# sandbox database (derived): /home/you/.local/share/goldman/goldman-sandbox.db
...
# Secrets (environment variables only)
# plaid-client-id: unset (env PLAID_CLIENT_ID)
# plaid-secret: unset (env PLAID_SECRET)
# smtp-password: unset (env SMTP_PASSWORD)
# typesafe-api-key: unset (env TYPESAFE_API_KEY)
# gcp-home-key: unset (env GCP_HOME_KEY)
```

With `[secrets]`, it lists the entries and says where each secret would come from, without reading them:

```text
[secrets]
plaid-client-id = "pass:plaid/client_id"

# Secrets (environment variables, then [secrets])
# plaid-client-id: pass entry plaid/client_id (env PLAID_CLIENT_ID unset)
# plaid-secret: unset (env PLAID_SECRET)
...
```

On a connected machine, it prints `# Server: <url>`, the server's configuration as the server read it when it started (secrets shown only as `***`, a pass entry, or `unset`), then the client's `[client]` table and whether `client-token` exists. `[server]` and `[schedule]` are not shown.

### Config keys

Every key in `config.toml`, by table. For where the file lives and an example, see [Configuration](#configuration).

| Key | Type | Default | Meaning |
|---|---|---|---|
| `timezone` | IANA zone name | system zone | Decides what "today" is and where day, week, and month boundaries fall, and when scheduled jobs run. |
| `week_start` | weekday name | `"monday"` | First day of a budget week. Case does not matter. |
| `database` | path | `~/.local/share/goldman/goldman.db` | The production SQLite database. The sandbox one is the same path with `-sandbox` before the suffix. Override: `GOLDMAN_DATABASE`. |
| `token_entry` | pass entry name | `"goldman/token.json"` | The `pass` entry holding Plaid access tokens. Override: `GOLDMAN_TOKEN_ENTRY`. |
| `plaid.environment` | `"sandbox"` or `"production"` | `"sandbox"` | Which Plaid environment to use. Override: `PLAID_ENV`. |
| `plaid.country_codes` | list of 2-letter codes | `["US"]` | Countries whose institutions Link offers. |
| `plaid.days_requested` | integer 1-730 | `730` | Days of history requested when an account is linked. It cannot change for an Item after linking. |
| `plaid.webhook_url` | `https://` URL or `""` | `""` | Webhook URL registered on new Items. |
| `plaid.redirect_uri` | `https://` URL or `""` | `""` | No longer used: OAuth redirects are not supported. Accepted with a warning; an `http://localhost` value is still refused outside sandbox. Remove it. |
| `plaid.refresh_enabled` | boolean | `false` | Allows `goldman sync --refresh` and the `refresh` job, which use Plaid's separately billed refresh add-on. |
| `link.port` | integer 1-65535 | `8765` | Port of the local linking page, on the machine running `goldman link`. |
| `alerts.thresholds` | list of numbers > 0 | `[0.5, 0.8, 1.0]` | Budget fractions that trigger an alert. Order does not matter; duplicates are dropped. |
| `alerts.single_charge_over` | quoted amount > 0 | `"250.00"` | Single-charge alert limit. Must be a string such as `"250.00"` or `"1,000"`, not a TOML number, and have at most two decimal places. |
| `alerts.category_limits` | table of name = quoted amount > 0 | empty | Per-category single-charge limits, matched by category name ignoring case. Each replaces `alerts.single_charge_over` for that category. |
| `email.host` | string | unset | SMTP server host. |
| `email.port` | integer 1-65535 | `1025` | SMTP server port. |
| `email.starttls` | boolean | `true` | Upgrade the SMTP connection with STARTTLS. |
| `email.ca_file` | path | unset | CA certificate to trust for the SMTP server (for example the Proton Bridge certificate). |
| `email.username` | string | unset | SMTP login. |
| `email.from` | string | unset | Sender address. |
| `email.to` | list of addresses | `[]` | Recipients. |
| `pubsub.subscription` | string | `"goldman-plaid"` | Pub/Sub subscription the webhook loop pulls, in the project named by the `gcp-home-key` key. |
| `pubsub.debounce_seconds` | integer >= 0 | `15` | Quiet time to wait after a webhook before syncing. |
| `pubsub.max_wait_seconds` | integer >= `debounce_seconds` | `60` | Longest time to delay a sync while webhooks keep arriving. |
| `secrets.<name>` | `"pass:<entry>"` | none | The `pass` entry holding a secret. See [Secrets](#secrets). |
| `server.bind` | IP address | `"0.0.0.0"` | Address `goldman server` listens on. A loopback address (`127.0.0.1`) keeps it to this machine and turns off the LAN announcement. |
| `server.port` | integer 1-65535 | `24443` | Port `goldman server` listens on. |
| `client.url` | `https://` URL | unset | The server this machine connects to. Written by `goldman connect`. |
| `client.fingerprint` | string | unset | The server certificate's SHA-256 fingerprint, pinned. Written by `goldman connect`. |
| `client.theme` | `"system"`, `"day"`, `"dusk"`, `"night"`, or `"auto"` | `"system"` | The [desktop app's theme](desktop-app.md#theme); `"system"` follows the desktop, `"auto"` the time of day. `"light"` and `"dark"` are still read, as `"day"` and `"night"`. |
| `client.auto_day_from` | `"HH:MM"` | `"07:00"` | When `"auto"` switches to day. Local time, 24-hour. |
| `client.auto_dusk_from` | `"HH:MM"` | `"18:00"` | When `"auto"` switches to dusk. Must be later than `auto_day_from`. |
| `client.auto_night_from` | `"HH:MM"` | `"21:00"` | When `"auto"` switches to night, which lasts until `auto_day_from` the next day. Must be later than `auto_dusk_from`. A file that breaks the order is refused at load. |

### Schedule keys

`[schedule]` in the server's `config.toml` sets when the [scheduled jobs](running-on-a-server.md#schedules) run. Change it with `goldman schedule set` (see [See and change the schedule](running-on-a-server.md#see-and-change-the-schedule)), or edit the file and restart the server. Times are `"HH:MM"` in the server's `timezone`, or `"off"` to not run that job. Unknown keys and bad values stop the server from starting, with every problem listed.

| Key | Type | Default | Runs |
|---|---|---|---|
| `sync-every-hours` | integer 1-24 | `4` | `sync` at hours 0, N, 2N, ... of each day. |
| `sync-minute` | integer 0-59 | `15` | The minute of those hours. |
| `refresh` | `"HH:MM"` or `"off"` | `"06:45"` | `refresh`, every day. Does nothing unless `plaid.refresh_enabled = true`. |
| `report-daily` | `"HH:MM"` or `"off"` | `"07:00"` | The daily report, every day. |
| `report-weekly` | `"DAY HH:MM"`, `"HH:MM"`, or `"off"` | `"mon 07:05"` | The weekly report, every week on DAY: `mon` to `sun` or the full name, any case. `"HH:MM"` alone means Monday. |
| `report-monthly` | `"HH:MM"` or `"off"` | `"07:10"` | The monthly report, on the 1st. |
| `report-quarterly` | `"HH:MM"` or `"off"` | `"07:15"` | The quarterly report, on 1 January, April, July, and October. |
| `report-annual` | `"HH:MM"` or `"off"` | `"07:20"` | The annual report, on 1 January. |
| `backup` | `"HH:MM"` or `"off"` | `"03:30"` | The backup, every day. |

For example, to sync every 2 hours on the hour, never send quarterly or annual reports, and send the weekly report on Friday afternoons:

```toml
[schedule]
sync-every-hours = 2
sync-minute = 0
report-quarterly = "off"
report-annual = "off"
report-weekly = "fri 17:30"
```

## Secrets

Secrets are the Plaid client ID and secret, the SMTP password, the decision model's API key (from TypeSafe, for Jev, the default), and the Google Cloud key. Only the server needs them. For each one, goldman uses the first of:

1. Its environment variable. Empty values are ignored and surrounding whitespace is stripped.
2. The `pass` entry `[secrets]` names for it, as `"pass:<entry>"`. goldman decrypts it with `gpg` itself, as `pass show` would, and uses the first line (the whole entry for `gcp-home-key`).

| Secret (`[secrets]` key) | Environment variable | Needed for |
|---|---|---|
| `plaid-client-id` | `PLAID_CLIENT_ID` | syncing and linking |
| `plaid-secret` | `PLAID_SECRET` | syncing and linking |
| `smtp-password` | `SMTP_PASSWORD` | email reports and alerts |
| `typesafe-api-key` | `TYPESAFE_API_KEY` | decision model classification (Jev) |
| `gcp-home-key` | `GCP_HOME_KEY` (the whole service-account JSON) | the webhook loop |

```toml
[secrets]
plaid-client-id = "pass:plaid/client_id"
plaid-secret = "pass:plaid/secret"
smtp-password = "pass:proton-bridge-smtp"
typesafe-api-key = "pass:typesafe-api"
gcp-home-key = "pass:gcp/home-key.json"
```

The server resolves a secret each time a job or request needs it, so it starts with the password store locked. While the store is locked, scheduled jobs and the webhook loop try again later, and commands that need a secret fail with ``Cannot read the pass entry <entry>. If the password store is locked, run `encamp secrets unlock` and try again.``

Secret values never go in `config.toml`. goldman refuses to start if the file has either of these:

- A key that looks like a secret outside `[secrets]`: any key containing `secret`, `password`, `passwd`, `apikey`, `api_key`, `token`, `private_key`, or `credential`, unless it ends in `_file` or `_entry`.
- A `[secrets]` value that doesn't start with `pass:`.

The error does not repeat the value.

goldman never prints or logs a secret's value. Any secret goldman has loaded is replaced by `***` in its log output.

Plaid access tokens are not configured here. The server writes them to its `pass` entry when you link an account (see [Where tokens are stored](linking-accounts.md#where-tokens-are-stored)). The device token is in `client-token` (see [Files](#files)).

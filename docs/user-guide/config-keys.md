# goldman config keys

Every key in `config.toml`, by table. For where the file lives and an example, see [Configuration](index.md#configuration). Back to the [user guide](index.md).

## Config keys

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
| `secrets.<name>` | `"pass:<entry>"` | none | The `pass` entry holding a secret. See [Secrets](index.md#secrets). |
| `server.bind` | IP address | `"0.0.0.0"` | Address `goldman server` listens on. A loopback address (`127.0.0.1`) keeps it to this machine and turns off the LAN announcement. |
| `server.port` | integer 1-65535 | `24443` | Port `goldman server` listens on. |
| `client.url` | `https://` URL | unset | The server this machine connects to. Written by `goldman connect`. |
| `client.fingerprint` | string | unset | The server certificate's SHA-256 fingerprint, pinned. Written by `goldman connect`. |
| `client.theme` | `"system"`, `"day"`, `"dusk"`, `"night"`, or `"auto"` | `"system"` | The [desktop app's theme](desktop-app.md#theme); `"system"` follows the desktop, `"auto"` the time of day. `"light"` and `"dark"` are still read, as `"day"` and `"night"`. |
| `client.auto_day_from` | `"HH:MM"` | `"07:00"` | When `"auto"` switches to day. Local time, 24-hour. |
| `client.auto_dusk_from` | `"HH:MM"` | `"18:00"` | When `"auto"` switches to dusk. Must be later than `auto_day_from`. |
| `client.auto_night_from` | `"HH:MM"` | `"21:00"` | When `"auto"` switches to night, which lasts until `auto_day_from` the next day. Must be later than `auto_dusk_from`. A file that breaks the order is refused at load. |

## Schedule keys

`[schedule]` in the server's `config.toml` sets when the [scheduled jobs](server.md#schedules) run. Change it with `goldman schedule set` (see [See and change the schedule](server.md#see-and-change-the-schedule)), or edit the file and restart the server. Times are `"HH:MM"` in the server's `timezone`, or `"off"` to not run that job. Unknown keys and bad values stop the server from starting, with every problem listed.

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

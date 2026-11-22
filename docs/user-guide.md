# goldman user guide

## Contents

- [Overview](#overview)
- [Installation](#installation)
- [Linking accounts](#linking-accounts)
  - [Before you start](#before-you-start)
  - [Open the Link page](#open-the-link-page)
  - [Link an account](#link-an-account)
  - [Fix a login](#fix-a-login)
  - [Remove an account](#remove-an-account)
  - [Import Items from the Plaid Quickstart](#import-items-from-the-plaid-quickstart)
  - [Banks that use OAuth](#banks-that-use-oauth)
  - [What token.json holds](#what-tokenjson-holds)
- [Configuration](#configuration)
  - [Where settings come from](#where-settings-come-from)
  - [Example config.toml](#example-configtoml)
  - [Config keys](#config-keys)
  - [Secrets](#secrets)
  - [Checking your configuration](#checking-your-configuration)
- [Reference](#reference)
  - [`goldman`](#goldman)
  - [`goldman config show`](#goldman-config-show)
  - [`goldman link`](#goldman-link)
  - [`goldman link list`](#goldman-link-list)
  - [`goldman link import`](#goldman-link-import)
  - [`goldman link remove`](#goldman-link-remove)
  - [`goldman link reset-login`](#goldman-link-reset-login)
  - [Environment variables](#environment-variables)
- [Troubleshooting](#troubleshooting)

## Overview

goldman tracks your spending from bank and card accounts and tells you when you are near a budget. Key concepts:

| Term | Meaning |
|---|---|
| Item | One login at one institution in Plaid. It covers one or more accounts. |
| Category | A budget bucket such as Groceries. Transfers and card payments are excluded from spending. |
| Budget | A spending cap for a category over a day, week, month, quarter, or year. |
| Report | An emailed summary of spending for a period. |
| Alert | An email sent when spending crosses a share of a budget, or a single charge is large. |

This release can link accounts (`goldman link`) and show its configuration (`goldman config show`). The commands that download transactions, set budgets, and send reports and alerts are not written yet. Several config keys below are read now but only take effect once those commands exist.

## Installation

Prerequisites: Python 3.13+ and [uv](https://docs.astral.sh/uv/).

Install from a checkout:

```sh
git clone https://github.com/1npo/goldman.git
cd goldman
uv tool install .
goldman --version
```

Expected output:

```text
goldman 0.1.0
```

Upgrade by pulling and reinstalling:

```sh
git pull
uv tool install --reinstall .
```

Uninstall:

```sh
uv tool uninstall goldman
```

## Linking accounts

goldman reads your accounts through [Plaid](https://plaid.com). Each bank or card login you link becomes an Item. Linking happens on a small web page that `goldman link` serves on the server itself, at `127.0.0.1`, so nothing is exposed to your network.

### Before you start

You need a Plaid account and its keys from the [Plaid dashboard](https://dashboard.plaid.com/developers/keys): a client ID and a secret for the environment you want.

| Environment | What it links | Logins |
|---|---|---|
| `sandbox` (default) | Plaid's test institutions, with fake data | `user_good` / `pass_good` |
| `production` | Your real accounts (needs production access approved by Plaid) | Your real bank logins |

goldman reads both from the environment or from a command you name, never from a file (see [Secrets](#secrets)). With [`pass`](https://www.passwordstore.org/):

```sh
pass insert plaid/client-id
pass insert plaid/sandbox-secret
```

```toml
# ~/.config/goldman/config.toml
[secrets]
plaid_client_id_command = "pass show plaid/client-id"
plaid_secret_command = "pass show plaid/sandbox-secret"
```

Or set `PLAID_CLIENT_ID` and `PLAID_SECRET` in the environment instead.

Sandbox and production use different secrets. To switch for one command:

```sh
PLAID_ENV=production PLAID_SECRET_COMMAND="pass show plaid/production-secret" goldman link
```

Plaid can limit how many Items your account creates, and every Item is billed. Don't link the same bank twice: use [Fix a login](#fix-a-login) instead of relinking.

### Open the Link page

On the server:

```sh
goldman link
```

```text
goldman link (SANDBOX) on http://127.0.0.1:8765/?k=bX3kQ9vR2mT7wL1pZ8yN4a
From another machine: ssh -L 8765:127.0.0.1:8765 myserver, then open the URL above.
Press Ctrl-C to stop.
```

The `k=` part is a key that is new each time `goldman link` starts. The page refuses to load without it.

The page only listens on the server. To use it from your laptop, open an SSH tunnel in another terminal, then open the printed URL in a desktop browser on the laptop:

```sh
ssh -L 8765:127.0.0.1:8765 myserver
```

Keep the same port on both sides of the tunnel: the page refuses requests whose address is not `127.0.0.1:<port>` or `localhost:<port>`. If goldman runs on the machine you are sitting at, `goldman link --open` opens the page in your browser.

The page shows the environment at the top (`SANDBOX` or `PRODUCTION`) and lists your linked Items with their accounts, link date, and whether each login is working. Press Ctrl-C in the terminal when you are done.

### Link an account

1. Click **Link an account**.
2. Pick your institution in the Plaid window and log in. In sandbox, pick First Platypus Bank and log in with `user_good` / `pass_good`.
3. Choose the accounts to share.

goldman saves the link to `token.json` as soon as Plaid confirms it, then looks up the full account names. The new Item appears in the list.

If the institution is already linked with some of the same accounts, the page asks what to do:

| Choice | Effect |
|---|---|
| **Fix the existing link** (recommended) | Opens the existing Item's login instead. Nothing new is linked. |
| **Replace it** | Saves the new Item, then removes the old one at Plaid and from `token.json`. |
| **Cancel** | Nothing is saved. |

If saving `token.json` fails right after linking (for example, the disk is full), the page says so and the terminal running `goldman link` prints the Item's id and access token once. Copy them somewhere private before closing that terminal: the Item exists at Plaid and is billed. After fixing the problem, restore it by writing a file such as `restore.json` (mode `600`) and importing it, then delete the file:

```json
{"items": {"<item_id>": {"access_token": "<access_token>", "environment": "sandbox"}}}
```

```sh
goldman link import restore.json && rm restore.json
```

### Fix a login

When a bank needs you to log in again (a changed password, expired consent, or new security questions), the Item's status on the page reads **login needed**. Click **Fix login** on that Item and log in again. The Item keeps its id and its history. Fix login also lets you add or remove accounts at that institution.

To try this in sandbox, force a sandbox Item into the "login needed" state first:

```sh
goldman link list                      # find the Item id
goldman link reset-login <ITEM_ID>
```

### Remove an account

Click **Remove** on the Item and confirm, or from the command line:

```sh
goldman link remove <ITEM_ID>
```

goldman asks Plaid to delete the Item (its access token stops working and Plaid stops billing for it), then deletes it from `token.json`. If Plaid has already deleted the Item, goldman just deletes the entry. This cannot be undone; to get the account back, link it again.

### Import Items from the Plaid Quickstart

If you linked accounts with the Plaid Quickstart app and its saved `tokens.json`, import those Items instead of relinking them:

```sh
goldman link import ~/dev/sandbox/quickstart/python/tokens.json
```

```text
ITEM    ENVIRONMENT  INSTITUTION          LINKED
8RqXyz  sandbox      First Platypus Bank  2026-11-22
Import these 1 Item(s) into /home/you/.config/goldman/token.json? [y/N]: y
Imported 1 Item(s).
```

goldman never prints the tokens. Items already in `token.json` are skipped. For imported Items in the configured environment, goldman then looks up their account names (this needs your Plaid keys; without them it says `Skipped looking up account details` and the import still succeeds).

### Banks that use OAuth

Many large US banks (Chase, Capital One, Wells Fargo, and others) log you in on their own site. In a desktop browser this opens in a pop-up and returns to the Link page by itself, so it works over the SSH tunnel with no extra setup. Use a desktop browser, not a phone.

Production OAuth needs production access approved in the Plaid dashboard, and some banks add their own steps there (Chase asks for Plaid's security questionnaire). Plaid's dashboard shows what is outstanding.

If a bank fails in the pop-up, you can give Link an HTTPS address to return to instead. With [Tailscale](https://tailscale.com) on the server:

1. `tailscale serve --https=443 http://127.0.0.1:8765` (the server becomes `https://<host>.<tailnet>.ts.net/`, reachable only from your tailnet).
2. In the Plaid dashboard, add `https://<host>.<tailnet>.ts.net/oauth-return` under **Allowed redirect URIs**.
3. Set `plaid.redirect_uri = "https://<host>.<tailnet>.ts.net/oauth-return"` in `config.toml`.
4. Run `goldman link`, and open the printed URL with `http://127.0.0.1:8765` replaced by `https://<host>.<tailnet>.ts.net`.

After the bank login, the browser returns to `/oauth-return`, which finishes the link.

### What token.json holds

`~/.config/goldman/token.json` (`token_file` in the config) holds the access token for every linked Item. An access token is a permanent key to read that Item's accounts, so treat the file like a password:

- goldman creates it with mode `600` in a `700` directory, writes it atomically, and locks it so two goldman processes cannot overwrite each other. If you loosen its mode, goldman sets it back to `600` and logs a warning.
- Don't copy it into a repository, a backup that others can read, or a chat. Don't `cat` it on a shared screen.
- It also records each Item's environment, institution, accounts, and link time. goldman only uses the entries whose environment matches `plaid.environment`, so sandbox and production Items can share the file.
- Under systemd, goldman reads `$CREDENTIALS_DIRECTORY/token.json` (from `LoadCredential=`) instead, and the linking commands refuse to change it there. Run `goldman link` as yourself, outside the service.

If the token for an Item is lost, the Item can't be used or removed through goldman: remove it in the Plaid dashboard and link the account again.

## Configuration

goldman runs with no config file at all: every key has a default. Create `~/.config/goldman/config.toml` only for what you want to change.

### Where settings come from

The config file is the first of these that is given:

1. `--config PATH`
2. `$GOLDMAN_CONFIG`
3. `$XDG_CONFIG_HOME/goldman/config.toml`, which is `~/.config/goldman/config.toml` unless `XDG_CONFIG_HOME` is set

A missing config file is not an error, even one named with `--config`: goldman uses the defaults.

For each setting, the first match wins:

1. An environment variable override, for the few keys that have one (see [Environment variables](#environment-variables)).
2. The config file.
3. The built-in default.

Paths in the config file may start with `~`. Relative paths are relative to the config file's directory. Relative paths in environment variables are relative to the current directory.

goldman checks the whole file when it starts. Unknown keys, wrong types, and out-of-range values are errors, and goldman lists every problem at once (see [Troubleshooting](#troubleshooting)).

### Example config.toml

Every key is optional. The values shown are the defaults unless the comment says otherwise.

```toml
timezone = "America/New_York"   # default: the system time zone ($TZ, else /etc/localtime, else UTC)
week_start = "monday"           # first day of a budget week: monday ... sunday
database = "~/.local/share/goldman/goldman.db"
token_file = "~/.config/goldman/token.json"

[plaid]
environment = "sandbox"              # or "production"
country_codes = ["US"]
days_requested = 730                 # history to request when linking (1-730); fixed per Item at link time
webhook_url = ""                     # https:// URL Plaid posts webhooks to
redirect_uri = ""                    # optional https:// OAuth redirect
refresh_enabled = false              # allow on-demand refresh (a separately billed Plaid add-on)

[link]
port = 8765                          # port of the local account-linking page

[classification]
min_confidence = 0.7                 # below this, a transaction goes to the review queue

[alerts]
thresholds = [0.5, 0.8, 1.0]         # alert at 50%, 80%, and 100% of a budget
single_charge_over = "250.00"        # alert on any single charge above this; a quoted string

[email]
host = "192.168.1.10"                # default: unset
port = 1025
starttls = true
ca_file = "~/.config/goldman/bridge-cert.pem"   # default: unset (system CAs)
username = "you@example.com"         # default: unset
from = "you@example.com"             # default: unset
to = ["you@example.com"]             # default: []

[pubsub]
project = "your-gcp-project"         # default: unset
subscription = "goldman-plaid"
debounce_seconds = 15
max_wait_seconds = 60

[secrets]
# Commands that print a secret (see Secrets). Each is optional; default: unset.
plaid_client_id_command = "pass show plaid/client-id"
plaid_secret_command = "pass show plaid/sandbox-secret"
smtp_password_command = "pass show email/bridge"
typesafe_api_key_command = "pass show typesafe/api-key"
gcp_home_key_command = "pass show gcp/home-key.json"
```

### Config keys

| Key | Type | Default | Meaning |
|---|---|---|---|
| `timezone` | IANA zone name | system zone | Decides what "today" is and where day, week, and month boundaries fall. |
| `week_start` | weekday name | `"monday"` | First day of a budget week. Case does not matter. |
| `database` | path | `~/.local/share/goldman/goldman.db` | SQLite database. Override: `GOLDMAN_DATABASE`. |
| `token_file` | path | `~/.config/goldman/token.json` | Where Plaid access tokens are stored. Override: `GOLDMAN_TOKEN_FILE`. |
| `plaid.environment` | `"sandbox"` or `"production"` | `"sandbox"` | Which Plaid environment to use. Override: `PLAID_ENV`. |
| `plaid.country_codes` | list of 2-letter codes | `["US"]` | Countries whose institutions Link offers. |
| `plaid.days_requested` | integer 1-730 | `730` | Days of history requested when an account is linked. It cannot change for an Item after linking. |
| `plaid.webhook_url` | `https://` URL or `""` | `""` | Webhook URL registered on new Items. |
| `plaid.redirect_uri` | `https://` URL or `""` | `""` | OAuth redirect URI. `http://localhost` or `http://127.0.0.1` is accepted only in sandbox. |
| `plaid.refresh_enabled` | boolean | `false` | Allows on-demand transaction refresh. |
| `link.port` | integer 1-65535 | `8765` | Port of the local linking page. |
| `classification.min_confidence` | number 0-1 | `0.7` | Minimum classifier confidence to accept a category. |
| `alerts.thresholds` | list of numbers > 0 | `[0.5, 0.8, 1.0]` | Budget fractions that trigger an alert. Order does not matter; duplicates are dropped. |
| `alerts.single_charge_over` | quoted amount > 0 | `"250.00"` | Single-charge alert limit. Must be a string such as `"250.00"` or `"1,000"`, not a TOML number, and have at most two decimal places. |
| `email.host` | string | unset | SMTP server host. |
| `email.port` | integer 1-65535 | `1025` | SMTP server port. |
| `email.starttls` | boolean | `true` | Upgrade the SMTP connection with STARTTLS. |
| `email.ca_file` | path | unset | CA certificate to trust for the SMTP server (for example the Proton Bridge certificate). |
| `email.username` | string | unset | SMTP login. |
| `email.from` | string | unset | Sender address. |
| `email.to` | list of addresses | `[]` | Recipients. |
| `pubsub.project` | string | unset | Google Cloud project holding the subscription. |
| `pubsub.subscription` | string | `"goldman-plaid"` | Pub/Sub subscription to pull webhooks from. |
| `pubsub.debounce_seconds` | integer >= 0 | `15` | Quiet time to wait after a webhook before syncing. |
| `pubsub.max_wait_seconds` | integer >= `debounce_seconds` | `60` | Longest time to delay a sync while webhooks keep arriving. |
| `secrets.plaid_client_id_command` | command | unset | Prints the Plaid client ID. |
| `secrets.plaid_secret_command` | command | unset | Prints the Plaid secret. |
| `secrets.smtp_password_command` | command | unset | Prints the SMTP password. |
| `secrets.typesafe_api_key_command` | command | unset | Prints the TypeSafe (Jev) API key. |
| `secrets.gcp_home_key_command` | command | unset | Prints the Google Cloud service-account key (JSON). |

### Secrets

Secrets are the Plaid client ID and secret, the SMTP password, the TypeSafe API key, and the Google Cloud key. goldman reads them only from the environment: an environment variable that holds the value, or a command that prints it. It never reads them from `config.toml` or from secret files.

| Secret | Value variable | Command variable | Command config key |
|---|---|---|---|
| `plaid-client-id` | `PLAID_CLIENT_ID` | `PLAID_CLIENT_ID_COMMAND` | `secrets.plaid_client_id_command` |
| `plaid-secret` | `PLAID_SECRET` | `PLAID_SECRET_COMMAND` | `secrets.plaid_secret_command` |
| `smtp-password` | `SMTP_PASSWORD` | `SMTP_PASSWORD_COMMAND` | `secrets.smtp_password_command` |
| `typesafe-api-key` | `TYPESAFE_API_KEY` | `TYPESAFE_API_KEY_COMMAND` | `secrets.typesafe_api_key_command` |
| `gcp-home-key` | `GCP_HOME_KEY` | `GCP_HOME_KEY_COMMAND` | `secrets.gcp_home_key_command` |

For each secret, goldman uses the first of these that is set (empty values are ignored):

1. The value variable, such as `PLAID_SECRET`. Surrounding whitespace is stripped.
2. The command variable, such as `PLAID_SECRET_COMMAND`.
3. The command config key, such as `secrets.plaid_secret_command`.

Commands:

- goldman runs a command only when it needs that secret, for example `goldman link` runs the Plaid ones. `goldman config show` never runs them.
- The command is split like a shell would split it, so quotes work (`pass show 'plaid/my secret'`), but no shell runs it: pipes, `;`, and `$VAR` are passed as plain text. To use shell features, write `sh -c '...'`.
- Its standard input and error stay on your terminal, so `pass` (through gpg's pinentry) can ask for your passphrase. goldman waits up to 120 seconds.
- goldman uses the first line of its output, the `pass` convention (later lines are notes). For `gcp-home-key` it uses the whole output, since the key is JSON.
- It must exit 0 and print something. Otherwise goldman stops with an error naming the command.

Secret values and IDs never go in `config.toml`. goldman refuses to start if the file has a key that looks like a secret (any key containing `secret`, `password`, `api_key`, `token`, `private_key`, or `credential`, unless it ends in `_command`, `_file`, `_dir`, or `_path`), or has `plaid.client_id`. The error does not repeat the value.

goldman never prints or logs a secret's value. Any secret goldman has loaded is replaced by `***` in its log output.

Plaid access tokens are not configured here. goldman writes them to `token.json` when you link an account (see [What token.json holds](#what-tokenjson-holds)).

### Checking your configuration

```sh
PLAID_SECRET=example-secret PLAID_CLIENT_ID_COMMAND="pass show plaid/client-id" goldman config show
```

Output with no config file (paths shortened):

```text
# Config file: /home/you/.config/goldman/config.toml (not found; defaults)

timezone = "America/New_York"
week_start = "monday"
database = "/home/you/.local/share/goldman/goldman.db"
...
[secrets]
# plaid-client-id: from command (env PLAID_CLIENT_ID_COMMAND); not run by config show
# plaid-secret: *** (env PLAID_SECRET)
# smtp-password: unset
# typesafe-api-key: unset
# gcp-home-key: unset
```

## Reference

### `goldman`

```sh
goldman [OPTIONS] [COMMAND]
```

With no command, goldman prints its help and exits 0. A terminal TUI will replace this later.

| Option | Default | Description |
|---|---|---|
| `--version` | | Print `goldman <version>` and exit. |
| `--config PATH` | `$GOLDMAN_CONFIG`, else `~/.config/goldman/config.toml` | Config file to read. A missing file means all defaults. |
| `--log-level LEVEL` | `WARNING` (or `$GOLDMAN_LOG_LEVEL`) | One of `debug`, `info`, `warning`, `error`, any case. Logs go to stderr. Lines start with a timestamp, except under systemd (when `JOURNAL_STREAM` is set), where the journal adds its own. |
| `--help` | | Show usage and the list of commands, then exit. |

Global options go before the command: `goldman --config ./test.toml config show`.

Exit codes: `0` success, `1` a goldman error (printed to stderr as `error: ...`), `2` a usage error such as an unknown option.

### `goldman config show`

Prints the effective configuration as TOML: the file found (or not), then every setting after defaults and overrides. Unset values appear as comments (`# host is unset`). The `[secrets]` table lists configured commands, then one comment per secret: `*** (env VAR)` when a value variable is set, `from command (...)` naming where the command came from, or `unset`. Secret values are never shown, and commands are not run.

The output is valid TOML, so `goldman config show > config.toml` gives a complete starting file.

### `goldman link`

```sh
goldman link [--open]
```

Starts the Link page on `http://127.0.0.1:<link.port>/` and prints its URL, including the per-run key, and an SSH tunnel command. Runs until Ctrl-C. See [Linking accounts](#linking-accounts).

| Option | Description |
|---|---|
| `--open` | Also open the URL in a browser on this machine. |

Needs the `plaid-client-id` and `plaid-secret` secrets (see [Secrets](#secrets)), and exits 1 naming whichever is missing or whose command failed. Exits 1 if the port is in use.

### `goldman link list`

Prints the Items for the configured Plaid environment: Item id, institution, accounts (name and mask), and link date. Never prints tokens.

```text
ITEM    INSTITUTION          ACCOUNTS                LINKED
8RqXyz  First Platypus Bank  Plaid Checking (0000)   2026-11-22
```

With nothing linked it prints `No sandbox Items are linked. Run goldman link.`

### `goldman link import`

```sh
goldman link import PATH [--yes]
```

Imports Items from a Plaid Quickstart `tokens.json` into `token.json`, after showing them and asking to confirm. Skips Items already present. See [Import Items from the Plaid Quickstart](#import-items-from-the-plaid-quickstart).

| Option | Description |
|---|---|
| `--yes`, `-y` | Don't ask to confirm. |

Exits 1 if `PATH` can't be read or isn't a valid tokens file, or if you answer no.

### `goldman link remove`

```sh
goldman link remove ITEM_ID [--yes]
```

Removes the Item at Plaid and deletes it from `token.json`, after asking to confirm. Exits 1 if the Item isn't in `token.json` for the configured environment, if Plaid refuses (the entry is kept), or if you answer no.

| Option | Description |
|---|---|
| `--yes`, `-y` | Don't ask to confirm. |

### `goldman link reset-login`

```sh
goldman link reset-login ITEM_ID
```

Sandbox only: makes a sandbox Item need a new login, so you can try **Fix login**. Exits 1 with `reset-login works only with plaid.environment = "sandbox"` in production.

### Environment variables

| Variable | Effect |
|---|---|
| `GOLDMAN_CONFIG` | Config file path, when `--config` is not given. |
| `GOLDMAN_LOG_LEVEL` | Default for `--log-level`. |
| `GOLDMAN_DATABASE` | Overrides `database`. |
| `GOLDMAN_TOKEN_FILE` | Overrides `token_file`. |
| `PLAID_ENV` | Overrides `plaid.environment` (`sandbox` or `production`, any case). |
| `PLAID_CLIENT_ID`, `PLAID_SECRET`, `SMTP_PASSWORD`, `TYPESAFE_API_KEY`, `GCP_HOME_KEY` | Secret values (see [Secrets](#secrets)). |
| `PLAID_CLIENT_ID_COMMAND`, `PLAID_SECRET_COMMAND`, `SMTP_PASSWORD_COMMAND`, `TYPESAFE_API_KEY_COMMAND`, `GCP_HOME_KEY_COMMAND` | Commands that print those secrets; override the `[secrets]` keys. |
| `CREDENTIALS_DIRECTORY` | Set by systemd. If it holds `token.json`, goldman reads that copy (read-only). |
| `XDG_CONFIG_HOME`, `XDG_DATA_HOME` | Move the default config and data directories. Ignored unless absolute. |
| `TZ` | Default `timezone`, when it names a zone. |

Empty environment variables are ignored.

## Troubleshooting

**`error: Invalid configuration:` followed by a list.** Each line names the file and the key, for example `/home/you/.config/goldman/config.toml: link.port must be between 1 and 65535 (got 0)`. Fix every listed key; goldman reports them all at once.

**`unknown key plaid.clientid`.** The key is misspelled or in the wrong table. Compare it with [Config keys](#config-keys).

**`alerts.single_charge_over must be a string such as "250.00"`.** Quote the amount. goldman never reads money from TOML numbers, so it cannot pick up a rounding error.

**`plaid.secret looks like a secret`.** Move the value out of `config.toml` into the environment variable or a command (see [Secrets](#secrets)). If the key is not a secret, it is still not a valid key: check the spelling.

**`plaid.client_id is not read from config.toml`**, **`secrets_dir is no longer supported`**, or **`secrets.plaid_secret_file is no longer supported`.** Older goldman versions read these. Remove them, and set the value variable or a `[secrets] *_command` key instead (see [Secrets](#secrets)).

**`plaid-secret command `pass show ...` (secrets.plaid_secret_command) exited with status 1`.** Run the command yourself to see its error. With `pass`, check the entry name (`pass ls`) and that gpg can decrypt it.

**`... printed nothing`** or **`... not found`.** The command printed an empty first line, or its program is not installed or not on `PATH`.

**`... is readable by other users; run chmod 600 on it`** (a warning in the log). Run the `chmod 600` it names.

**`error: plaid-client-id is not set.`** or **`plaid-secret is not set.`** from `goldman link`. Set `PLAID_CLIENT_ID` and `PLAID_SECRET`, or their commands. See [Before you start](#before-you-start).

**The page says `Open the URL that goldman link printed`.** The address is missing the `?k=...` key, or `goldman link` was restarted and the key changed. Open the URL from the latest run.

**The page says `Wrong host`.** The browser's address must be `127.0.0.1:<port>` or `localhost:<port>` with the same port goldman listens on. Use `ssh -L 8765:127.0.0.1:8765`, not a different local port.

**`Cannot listen on 127.0.0.1:8765`.** Another program (or another `goldman link`) has the port. Stop it, or set a different `link.port`.

**`Plaid link/token/create failed (INVALID_API_KEYS)`.** The client ID and secret don't match each other or the environment. Sandbox and production have different secrets.

**`token.json is read-only here`.** goldman is reading the systemd credential copy (`CREDENTIALS_DIRECTORY` is set). Run `goldman link` in a normal shell.

**A bank's login window closes without linking.** For OAuth banks, use a desktop browser and allow pop-ups for the page. If it still fails, set up the [redirect fallback](#banks-that-use-oauth).

# Real-time updates

Part of the [goldman user guide](../USER_GUIDE.md).

- [How it works](#how-it-works)
- [Set up webhooks](#set-up-webhooks)
- [Check that webhooks arrive](#check-that-webhooks-arrive)
- [Turn on the webhook loop](#turn-on-the-webhook-loop)
- [What the server does with each webhook](#what-the-server-does-with-each-webhook)
- [Latency](#latency)

Instead of waiting for the next scheduled sync, the server can react when Plaid announces new transactions: its webhook loop syncs an Item as soon as its webhook arrives. This needs a small Google Cloud setup. The scheduled sync keeps running too; it catches anything a webhook missed.

## How it works

```text
Plaid ──webhook──▶ relay (Cloud Run) ──▶ Pub/Sub goldman-plaid ──pull──▶ goldman server
```

Plaid sends a webhook to the relay when an Item has new transactions (`TRANSACTIONS/SYNC_UPDATES_AVAILABLE`) or needs attention (`ITEM/ERROR`, `ITEM/PENDING_EXPIRATION`). A webhook says only that something changed; it has no transaction data or tokens in it.

1. The relay checks Plaid's signature on every request and rejects anything not signed by Plaid.
2. It queues each verified webhook in the Pub/Sub subscription `goldman-plaid`, which keeps it for 7 days.
3. The server pulls the queue and syncs the Item (then categorizes and checks alerts, as `goldman sync` does).
4. Only then does the server remove the webhook from the queue.

If the server stops or a sync fails, the webhook stays queued and is handled later.

Webhooks don't make Plaid see a purchase sooner. Plaid still checks each bank 1 to 4 times a day (see [How often new transactions arrive](syncing.md#how-often-new-transactions-arrive)). They let goldman sync within seconds of Plaid seeing a purchase, instead of at the next scheduled sync.

## Set up webhooks

1. Create the Google Cloud resources and deploy the relay, as in the developer guide's [GCP infrastructure](../developer-guide/gcp-infrastructure.md#gcp-infrastructure). That ends with the relay's URL and a service-account key in `pass` at `gcp/home-key.json`.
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

   Run it again after switching the server to the other Plaid environment, and whenever `webhook_url` changes. One relay serves one Plaid environment; see [GCP infrastructure](../developer-guide/gcp-infrastructure.md#gcp-infrastructure) for switching it to production.

## Check that webhooks arrive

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

`set-webhook` also makes Plaid send `ITEM/WEBHOOK_UPDATE_ACKNOWLEDGED` to the new URL, so that message shows up in the queue too.

- `--auto-ack` removes the messages you pulled; leave it off to only look.
- While the server's webhook loop runs, it takes the messages first, so this check is for before you turn it on.

A request without a Plaid signature, such as this one, gets `401`:

```sh
curl -s -o /dev/null -w '%{http_code}\n' -X POST https://goldman-relay-532034962511.us-east1.run.app -d '{}'
# 401
```

A `503` from the relay means it couldn't get a key from Plaid; its logs say why.

## Turn on the webhook loop

The webhook loop is part of `goldman server` and always runs. It needs Google Cloud credentials: the `gcp-home-key` secret (the whole service-account JSON, whose `project_id` names the project), else [Application Default Credentials](https://cloud.google.com/docs/authentication/application-default-credentials). Give the server the key and restart it:

```toml
[secrets]
gcp-home-key = "pass:gcp/home-key.json"
```

`config.toml` needs no other Google Cloud settings. `goldman doctor` shows a `pubsub` check that passes once the subscription can be pulled.

Until the server has credentials (or while its password store is locked), the loop logs a warning, such as `No Google Cloud credentials. ...; pulling again in 60 s`, and tries again every minute; the API and the scheduled jobs carry on.

If the machine has Application Default Credentials from `gcloud` for another purpose, the server uses them, so make sure they can't pull a subscription you don't mean it to.

Clients are told too. After 3 failed pulls in a row, or if the loop stops for good, every command on every client prints the reason on stderr after its output, until a pull works again (or, for a stopped loop, until the server restarts):

```text
warning: the server cannot pull webhooks from Pub/Sub (3 failures since 2026-12-16T07:00:00Z): No Google Cloud credentials. ...
```

`goldman doctor` shows the same in its `webhook loop` check, and `goldman logs` shows each failure.

The webhooks, syncs, and acknowledgements are logged at `INFO`, which `goldman server` logs by default. See them from any client with [`goldman logs`](reference.md#goldman-logs).

The server reads the linked Items from the token entry on every sync, so an Item you link while it runs is picked up without a restart. It uses only webhooks of its own Plaid environment and removes others from the queue unused. When it stops, it finishes a sync in progress and leaves any webhooks it hasn't synced in the queue.

## What the server does with each webhook

| Webhook | What happens |
|---|---|
| `TRANSACTIONS/*` (`SYNC_UPDATES_AVAILABLE`, and the older `DEFAULT_UPDATE`, `INITIAL_UPDATE`, `HISTORICAL_UPDATE`) | The Item is synced once it has been quiet for `pubsub.debounce_seconds` (15), or `pubsub.max_wait_seconds` (60) after its first webhook if more keep coming. One sync covers every webhook for the Item. |
| `ITEM/ERROR` with `ITEM_LOGIN_REQUIRED` | The Item is marked as needing a new login, and you get one email: `<bank> needs you to log in again`. |
| `ITEM/PENDING_EXPIRATION`, `ITEM/PENDING_DISCONNECT` | The Item is marked as disconnecting soon, and you get one email: `<bank> will disconnect soon`. Renew it with Fix login. |
| `ITEM/LOGIN_REPAIRED` | The Item is marked OK again. A successful sync does the same. |
| `ITEM/WEBHOOK_UPDATE_ACKNOWLEDGED` | Logged (Plaid confirming `set-webhook`). |
| Other `ITEM` webhooks (other errors, revoked access, new accounts available) | Logged as a warning, with what to do. |
| Anything else, or a webhook for an Item not linked in this environment | Logged and dropped. |

Status emails go out once per Item, status, and day, and only when the status changes. The status is recorded even when the email can't go out:

- **Email isn't configured:** a warning is logged.
- **Sending fails** (the mail server is down):
  - The email is tried again after 1 minute, then 2, 4, 8, 16, and 32 minutes: 7 tries over about an hour.
  - After the last it is dropped, with an error in the log.
  - The retries are kept in memory, so a restart drops them.

When a sync fails (Plaid is down, the password store is locked), the server keeps the Item's webhooks and tries again after 1 minute, then 2, 4, and so on up to every 30 minutes, until a sync succeeds.

With no webhook for 6 hours, the loop syncs every Item anyway.

## Latency

A webhook reaches the server within a few seconds of Plaid sending it, and the sync starts 15 seconds later (`pubsub.debounce_seconds`). The wait that matters is earlier: Plaid only sees a purchase when it next polls the bank, 1 to 4 times a day (see [How often new transactions arrive](syncing.md#how-often-new-transactions-arrive)).

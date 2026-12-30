# Architecture overview

The modules of goldman and how they relate. The layers, inputs, and external systems are in the [developer guide](../DEVELOPER_GUIDE.md#architecture).

- [Module map](#module-map)
- [Dependencies](#dependencies)
- [Data ownership](#data-ownership)
- [Key flows](#key-flows)

## Module map

```mermaid
flowchart TD
    cli --> client
    cli <--> ui
    ui --> client
    cli --> server
    client -. HTTPS .-> server
    server --> sync
    server --> domain
    server --> services
    sync --> domain
    sync --> services
    domain <--> storage
    services --> domain
    server --> storage
    sync --> storage
    ui --> server
    cli --> domain
    cli --> storage
    cli --> services
    cli --> mdns
    ui --> mdns
    server --> mdns
    cli --> doctor
    server <--> doctor
    relay -. Pub/Sub .-> server
```

| Module | Purpose | Status | Doc |
|---|---|---|---|
| cli | The command line | Implemented | [cli](modules/cli.md) |
| ui | The desktop app | Implemented | [ui](modules/ui.md) |
| server | API, jobs, webhook loop | Implemented | [server](modules/server.md) |
| client | Reaching the server | Implemented | [client](modules/client.md) |
| sync | Syncing Plaid into storage | Implemented | [sync](modules/sync.md) |
| domain | Rules about money and records | Implemented | [domain](modules/domain.md) |
| storage | The database | Implemented | [storage](modules/storage.md) |
| services | External services | Implemented | [services](modules/services.md) |
| config | Settings and secrets | Implemented | [config](modules/config.md) |
| system | Operating system seams and logging | Implemented | [system](modules/system.md) |
| relay | Webhook relay (Python) | Implemented | [relay](modules/relay.md) |

The diagram leaves out `config`, `system`, `secrets`, `error`, and `logging`, which most modules use. Smaller files are covered by a module doc: `secrets.rs` in config, `logging.rs` in system, `mdns.rs` in client, `doctor.rs` in server. `error.rs` is the one `Error` enum. Behavior IDs such as `DOMAIN-B001` are listed in each module doc; only a few tests name theirs yet.

## Dependencies

What each module imports from the others, apart from `error`, which most of them use.

| Module | Depends on |
|---|---|
| cli | client, config, domain, system, server, storage, services, ui, doctor, logging, mdns |
| ui | client, config, system, server, cli, logging, mdns |
| server | domain, storage, services, sync, config, system, secrets, doctor, logging, mdns |
| client | server |
| mdns | none |
| sync | domain, storage, services, secrets |
| domain | storage |
| storage | domain |
| services | domain, config, system, secrets |
| config | domain, system, secrets |
| secrets | config, services |
| system | none |
| logging | config, secrets, server |
| doctor | domain, secrets, server |
| error | domain, services |
| relay | no goldman code; Plaid and Pub/Sub |

### Improper dependencies

These point against the [layers](../DEVELOPER_GUIDE.md#layers). They are recorded as the code is.

| From | To | What it imports |
|---|---|---|
| client | server | header names, `DEFAULT_PORT`, the `User-Agent` wording (`server::clients::agent`) |
| ui | cli | `Remote`, `NetworkRemote`, `retire` |
| ui | server | `hostname`, log book types, Link result types |
| logging | server | `runtime::LogBook`, `LogEntry` |
| doctor | server | `runtime::WebhookState` (server calls doctor, so they form a cycle) |
| secrets | services | `gpg` (services uses `secrets`, so they form a cycle) |
| error | domain, services | their error types |

## Data ownership

| Data | Owning module |
|---|---|
| The database (Items, accounts, transactions, categories, budgets, rules, classifications, links, settings, sync cursors, balances, sent log) | storage holds it; domain and sync decide its changes |
| Plaid access tokens (`pass` entry) | services (`tokens`) |
| `config.toml` | config; the server edits `[schedule]`, clients edit `[client]` |
| `client-token` | config |
| `client-about.json` | config |
| `keybindings.toml` | ui |
| Server certificate and key, `devices.json`, `jobs.json`, `logs/server.jsonl` | server |
| The database copies in `backups/` | storage writes them; the server's jobs and `db backup` decide when |
| The app's layout choices (the webview's `localStorage`) | ui |
| Plaid's webhook verification keys (cache) | relay |

## Key flows

### A webhook leads to a sync

```mermaid
sequenceDiagram
    participant P as Plaid
    participant R as relay
    participant Q as Pub/Sub
    participant S as server
    participant Y as sync
    participant D as storage
    P->>R: webhook
    R->>Q: publish if verified
    S->>Q: pull
    S->>Y: sync_item after a quiet spell
    Y->>P: fetch pages
    Y->>D: apply pages and cursor, one transaction
    S->>Q: acknowledge
    S->>Y: classify_synced, check_alerts
```

### A client makes a change

```mermaid
sequenceDiagram
    participant C as cli or ui
    participant S as server
    participant M as domain
    participant D as storage
    C->>S: request with device token
    S->>M: operation
    M->>D: one Tx, committed
    S-->>C: the record, and any alerts sent
    S-->>C: event on each open stream
```

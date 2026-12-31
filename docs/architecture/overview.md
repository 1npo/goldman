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
    cli --> ui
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
    cli --> domain
    cli --> storage
    cli --> services
    cli --> mdns
    ui --> mdns
    ui --> services
    ui --> domain
    client --> mdns
    server --> mdns
    cli --> doctor
    server --> doctor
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

The diagram leaves out `config`, `system`, `secrets`, `error`, `logging`, and `protocol`, which most modules use.

Smaller files are covered by a module doc:

| File | Module doc |
|---|---|
| `secrets.rs` | config |
| `logging` | system |
| `mdns.rs` | client |
| `doctor.rs` | server |
| `protocol.rs` (what the server and its clients both know) | server |

`error.rs` is the one `Error` enum. Behavior IDs such as `DOMAIN-B001` are listed in each module doc, and the tests that cover them name them.

## Dependencies

What each module imports from the others, apart from `error`, which most of them use.

| Module | Depends on |
|---|---|
| cli | client, config, domain, system, server, storage, services, ui, doctor, logging, mdns, protocol |
| ui | client, config, system, logging, mdns, protocol, services, domain |
| server | domain, storage, services, sync, config, system, secrets, doctor, logging, mdns, protocol |
| client | config, mdns, protocol |
| mdns | none |
| protocol | none |
| sync | domain, storage, services, secrets |
| domain | storage |
| storage | domain |
| services | domain, config, system, secrets |
| config | domain, system, secrets |
| secrets | config, system |
| system | domain |
| logging | config, secrets |
| doctor | domain, secrets |
| error | domain, services |
| relay | no goldman code; Plaid and Pub/Sub |

### Improper dependencies

These point against the [layers](../DEVELOPER_GUIDE.md#layers). They are recorded as the code is.

| From | To | What it imports |
|---|---|---|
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

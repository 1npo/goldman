# Documentation index

```text
docs/                                           # Project documentation
├── README.md                                   # This documentation index
├── GLOSSARY.md                                 # Project language
├── USER_GUIDE.md                               # For people using goldman
├── DEVELOPER_GUIDE.md                          # For people maintaining goldman
├── developer-guide/                            # Pages of the developer guide
│   ├── debugging.md                            # Logs and common failures
│   ├── gcp-infrastructure.md                   # The relay's Google Cloud resources
│   ├── llm-prompts.md                          # Prompts for common tasks
│   ├── making-changes.md                       # A recipe per common change
│   ├── screen-reader-checklist.md              # What to listen for with Orca
│   ├── testing.md                              # Sandbox, golden, relay and release tests
│   └── ui-harness.md                           # Driving the desktop app headless
├── architecture/                               # Modules and how they relate
│   ├── overview.md                             # Architecture overview
│   └── modules/                                # One doc per architectural module
│       ├── cli.md                              # cli
│       ├── client.md                           # client
│       ├── config.md                           # config and secrets
│       ├── domain.md                           # domain
│       ├── relay.md                            # relay
│       ├── server.md                           # server
│       ├── services.md                         # services
│       ├── storage.md                          # storage
│       ├── sync.md                             # sync
│       ├── system.md                           # system and logging
│       └── ui.md                               # ui (desktop app)
├── images/                                     # Screenshots, retaken by scripts/screenshots.sh
├── requests/                                   # Written change requests
│   ├── 2026-11-21-initial-request.md           # goldman: planning prompt
│   ├── 2026-12-26-changes.md                   # Sidebar
│   ├── 2026-12-27-animations.md                # Animations
│   ├── 2026-12-28-changes.md                   # Miscellaneous
│   └── 2026-12-30-various.md                   # Balances
├── user-guide/                                 # Pages of the user guide
│   ├── accessibility.md                        # What the desktop app does for accessibility, and what is untested
│   ├── alerts.md                               # Alerts
│   ├── amazon-and-paypal.md                    # Amazon orders, and Amazon and PayPal reconciliation
│   ├── categorizing.md                         # Transaction categories and rules
│   ├── configuration.md                        # Configuration and secrets
│   ├── desktop-app.md                          # The desktop app, view by view
│   ├── linking-accounts.md                     # Fixing and removing linked accounts
│   ├── querying-your-data.md                   # The database and its views
│   ├── real-time-updates.md                    # Webhooks
│   ├── reference.md                            # Every command and environment variable
│   ├── reports.md                              # Emailed reports
│   ├── running-on-a-server.md                  # systemd, schedules, backups
│   ├── screenshots.md                          # Screenshot gallery of the desktop app
│   ├── server-and-clients.md                   # Setting up a server and connecting devices
│   └── syncing.md                              # How syncing behaves
└── work/                                       # For agents
    ├── health-checks/                          # Health check reports
    │   ├── health-check-2026-12-28.md          # Health check: 2026-12-28
    │   └── health-check-2026-12-30.md          # Health check: 2026-12-30
    └── plans/                                  # One plan file per work effort
        ├── plan-2026-11-21-initial-build.md    # goldman: implementation plan
        ├── plan-2026-11-29-paypal-amazon-ingest.md # Amazon ingest and PayPal/Amazon reconciliation
        ├── plan-2026-12-06-rust-rewrite.md     # Rust rewrite, client/server split, and Tauri UI
        ├── plan-2026-12-19-qa-0-22.md          # Fixes from the QA of goldman 0.22.0
        ├── plan-2026-12-20-navigation-bulk-edit-rules.md # Page keys, bulk edit, rules and re-categorizing, About page
        ├── plan-2026-12-20-themes.md           # Day, dusk, and night themes
        ├── plan-2026-12-26-changes.md          # The 2026-12-26 changes
        ├── plan-2026-12-27-ui-performance-and-system.md # UI performance, the Dot Spinner, and the System page
        ├── plan-2026-12-28-changes.md          # The 2026-12-28 changes, released as 0.39.0
        ├── plan-2026-12-28-health-check-fixes.md # Fixes for health check findings H-01 to H-06
        ├── plan-2026-12-29-actions-button.md   # Actions button on Transactions and client table spacing
        ├── plan-2026-12-30-about-dialog.md     # The About dialog redesign
        ├── plan-2026-12-30-amazon-import-dialog.md # Import button and Amazon import dialog
        └── plan-2026-12-31-wcag-aa.md          # WCAG 2.2 AA for the desktop app
```

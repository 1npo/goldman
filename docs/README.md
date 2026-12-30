# Documentation index

```text
docs/                                           # Project documentation
├── README.md                                   # This documentation index
├── GLOSSARY.md                                 # Project language
├── USER_GUIDE.md                               # For people using goldman
├── DEVELOPER_GUIDE.md                          # For people maintaining goldman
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
├── health-checks/                              # Health check reports
│   └── 2026-12-28.md                           # Health check: 2026-12-28
├── images/                                     # Screenshots, retaken by scripts/screenshots.sh
│   ├── budgets-day.png, -dusk.png, -night.png  # Budgets in each theme, for the README
│   └── <page>.png                              # One per page, for the screenshot gallery
├── requests/                                   # Written change requests
│   ├── 2026-11-21-initial-request.md           # goldman: planning prompt
│   ├── 2026-12-26-changes.md                   # Sidebar
│   ├── 2026-12-27-animations.md                # Animations
│   └── 2026-12-28-changes.md                   # Miscellaneous
├── user-guide/                                 # Pages the user guide links to
│   └── screenshots.md                          # Screenshot gallery of the desktop app
└── work/                                       # Plans, one folder per effort
    ├── 2026-11-21-initial-build/               # goldman: implementation plan
    │   └── plan.md                             # Plan and progress
    ├── 2026-11-29-paypal-amazon-ingest/        # goldman: Amazon ingest and PayPal/Amazon reconciliation
    │   └── plan.md                             # Plan and progress
    ├── 2026-12-06-rust-rewrite/                # goldman: Rust rewrite, client/server split, and Tauri UI
    │   ├── phase-2-checklist.md                # Behaviors the rewrite had to keep
    │   └── plan.md                             # Plan and progress
    ├── 2026-12-19-qa-0-22/                     # 004: Fixes from the user's QA of goldman 0.22.0
    │   └── plan.md                             # Plan and progress
    ├── 2026-12-20-navigation-bulk-edit-rules/  # 006: Page navigation keys, sidebar hints, bulk edit, rules and re-categorizing in the client, About page
    │   └── plan.md                             # Plan and progress
    ├── 2026-12-20-themes/                      # 005: Day, dusk, and night themes (like OpenBridge), with a sidebar picker
    │   └── plan.md                             # Plan and progress
    ├── 2026-12-26-changes/                     # 007: Plan for the 2026-12-26 changes
    │   └── plan.md                             # Plan and progress
    ├── 2026-12-27-ui-performance-and-system/   # 009: UI performance, the Dot Spinner, and the System page
    │   └── plan.md                             # Plan and progress
    ├── 2026-12-28-changes/                     # 010: Plan for the 2026-12-28 changes
    │   ├── design.md                           # What was asked, designed and produced
    │   └── plan.md                             # Plan, notes and progress
    ├── 2026-12-28-health-check-fixes/          # Fixes for health check findings H-01 to H-06
    │   ├── design.md                           # What was asked, designed and produced
    │   └── plan.md                             # Plan, notes and progress
    └── 2026-12-29-actions-button/              # Actions button on Transactions and client table spacing
        ├── design.md                           # What was asked, designed and produced
        └── plan.md                             # Notes and progress
```

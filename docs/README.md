# Documentation index

```text
docs/                                           # Project documentation
├── README.md                                   # This documentation index
├── GLOSSARY.md                                 # Project language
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
├── developer-guide/                            # For people maintaining goldman
│   ├── index.md                                # goldman developer guide
│   ├── architecture.md                         # Architecture
│   ├── build-and-release.md                    # Build, release, and deploy
│   ├── conventions.md                          # Conventions and configuration
│   ├── debugging.md                            # Debugging
│   ├── gcp-infrastructure.md                   # GCP infrastructure
│   ├── getting-started.md                      # Getting started
│   ├── gotchas.md                              # Gotchas
│   ├── how-to-make-changes.md                  # How to make changes
│   ├── llm-prompts.md                          # LLM prompts
│   ├── repository-layout.md                    # Repository layout
│   └── testing.md                              # Testing
├── health-checks/                              # Health check reports
│   └── 2026-12-28.md                           # Health check: 2026-12-28
├── images/                                     # Screenshots
│   └── budgets.png                             # The Budgets view, for the README
├── requests/                                   # Written change requests
│   ├── 2026-11-21-initial-request.md           # goldman: planning prompt
│   ├── 2026-12-26-changes.md                   # Sidebar
│   ├── 2026-12-27-animations.md                # Animations
│   └── 2026-12-28-changes.md                   # Miscellaneous
├── user-guide/                                 # For people using goldman
│   ├── index.md                                # goldman user guide
│   ├── commands.md                             # goldman command reference
│   ├── config-keys.md                          # goldman config keys
│   ├── desktop-app.md                          # The desktop app
│   ├── recipes.md                              # goldman recipes
│   ├── server.md                               # Run the goldman server
│   └── views.md                                # Views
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
    └── 2026-12-28-changes/                     # 010: Plan for the 2026-12-28 changes
        └── plan.md                             # Plan and progress
```

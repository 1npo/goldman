# Documentation index

```text
docs/                                             # Project documentation
├── README.md                                     # [LIVING | AGENT] This documentation index
├── user-guide.md                                 # [LIVING | HUMAN] For people using goldman
├── developer-guide.md                            # [LIVING | HUMAN] For people maintaining goldman
├── health-checks/                                # Health check reports
│   └── 2026-12-28.md                             # [RECORD | AGENT] First health check
└── plans/                                        # Earlier change requests and plans
    ├── 001-plan.md                               # [RECORD | AGENT] Plan: goldman: implementation plan
    ├── 002-paypal-amazon-ingest-plan.md          # [RECORD | AGENT] Plan: goldman: Amazon ingest and PayPal/Amazon reconciliation
    ├── 003-phase-2-checklist.md                  # [RECORD | AGENT] Plan: Phase 2 checklist: domain behaviours the Python tests pin down
    ├── 003-rust-rewrite-plan.md                  # [RECORD | AGENT] Plan: goldman: Rust rewrite, client/server split, and Tauri UI
    ├── 004-qa-0-22-plan.md                       # [RECORD | AGENT] Plan: 004: Fixes from the user's QA of goldman 0.22.0
    ├── 005-day-dusk-night-themes-plan.md         # [RECORD | AGENT] Plan: 005: Day, dusk, and night themes (like OpenBridge), with a sidebar picker
    ├── 006-navigation-bulk-edit-rules-about-plan.md # [RECORD | AGENT] Plan: 006: Page navigation keys, sidebar hints, bulk edit, rules and re-categorizing in the client, About page
    ├── 007-changes-2026-12-26.md                 # [RECORD | HUMAN] Change request: Sidebar
    ├── 007-changes-2026-12-26-plan.md            # [RECORD | AGENT] Plan: 007: Plan for the 2026-12-26 changes
    ├── 008-changes-2026-12-27.md                 # [RECORD | HUMAN] Change request: Animations
    ├── 009-ui-performance-and-system-plan.md     # [RECORD | HUMAN] Request and plan: 009: UI performance, the Dot Spinner, and the System page
    ├── 00-initial-request.md                     # [RECORD | HUMAN] Change request: goldman: planning prompt
    ├── 010-changes-2026-12-28.md                 # [RECORD | HUMAN] Change request: Miscellaneous
    └── 010-changes-2026-12-28-plan.md            # [RECORD | AGENT] Plan: 010: Plan for the 2026-12-28 changes

# LIVING: maintained to reflect the current project
# RECORD: preserves a decision or an individual effort
# HUMAN: changes in meaning require your approval
# AGENT: the agent may maintain it without separate approval
```

## Uncovered areas

The conversion to the SDLC documentation standard is not complete: there is no glossary and no architecture documentation. See the [health check of 2026-12-28](health-checks/2026-12-28.md).

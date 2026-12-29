# goldman developer guide

What a developer needs to maintain goldman, from clone to release. To use goldman, read the [user guide](../user-guide/index.md) instead.

goldman is a personal finance tool for a home server. It captures transactions through Plaid, classifies them into transaction categories (which roll up into budget categories), stores them in SQLite, and emails reports and alerts. It is one Rust binary, `goldman`, that is the server (`goldman server`: an HTTPS API, the scheduled jobs, and the Plaid webhook loop), the command-line client (every other command), and, with the `ui` feature (on by default), the desktop app (`goldman ui`, Tauri v2). It targets Linux and Windows on x86_64. The webhook relay in `relay/` is a separate Python service on Cloud Run.

goldman was a Python application until 0.20.0. The Rust rewrite kept its commands, outputs, config, database schema, and token store (the compatibility contract in [docs/work/2026-12-06-rust-rewrite/plan.md](../work/2026-12-06-rust-rewrite/plan.md)), so a database or `config.toml` from a Python release works unchanged. The plan records the design decisions and their reasons, phase by phase.

## Pages

| Page | What it is for |
|---|---|
| [Getting started](getting-started.md) | Set up a clone, build, test, and run goldman against a throwaway server |
| [Repository layout](repository-layout.md) | Find where something lives |
| [Architecture](architecture.md) | How the pieces fit: layers, inputs, external systems, design decisions |
| [How to make changes](how-to-make-changes.md) | A recipe for each common change |
| [Testing](testing.md) | The test targets, the fakes and fixtures, and what isn't tested |
| [Conventions and configuration](conventions.md) | Code rules, and configuring a development setup |
| [Build, release, and deploy](build-and-release.md) | Versions, CI/CD pipelines, artifacts, and deployment |
| [GCP infrastructure](gcp-infrastructure.md) | The webhook relay's cloud resources: setup and operations |
| [Debugging](debugging.md) | Logs, running one part alone, reproducing a failure, common errors |
| [Gotchas](gotchas.md) | Things that surprise people |
| [LLM prompts](llm-prompts.md) | Prompts for common tasks |

The modules themselves (what each owns, its interface, and its behavior) are documented in [the architecture overview](../architecture/overview.md) and its module docs.

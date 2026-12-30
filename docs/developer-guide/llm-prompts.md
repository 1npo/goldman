# LLM prompts

Part of the [goldman developer guide](../DEVELOPER_GUIDE.md).

Each prompt assumes the repository root as the working directory.

**Fix a failing test or build**

> Run `scripts/capped.sh scripts/ci-check.sh`. Read `docs/DEVELOPER_GUIDE.md` (Testing, Code conventions) and `docs/developer-guide/testing.md`. Find the root cause of each failure and fix it without weakening tests or editing golden fixtures. Done means it passes.

**Add a feature**

> Read `docs/DEVELOPER_GUIDE.md` (Architecture), `docs/developer-guide/making-changes.md`, and the module docs in `docs/architecture/modules/` for what you touch.
>
> Work test-first: unit tests over the fakes, an integration test only where a real disk, socket, or process is the point.
>
> Update `docs/USER_GUIDE.md`, `docs/DEVELOPER_GUIDE.md`, their pages, and `docs/architecture/`.
>
> Done means `scripts/capped.sh scripts/ci-check.sh` passes and the docs are updated.

**Review a change**

> Review `git diff main` for correctness, floats used for money, secrets in code or logs, I/O in `domain/`, unit tests that touch the system, and API changes without a matching client change. Report findings with file and line.

**Update docs after a change**

> Read `git diff main`, then update `README.md`, `docs/USER_GUIDE.md`, `docs/DEVELOPER_GUIDE.md`, their pages in `docs/user-guide/` and `docs/developer-guide/`, and `docs/architecture/` wherever behaviour, setup, or structure changed. Every command shown must be run first.

# Conventions and configuration

## Code conventions

- Edition 2024, `rustfmt` defaults, and clippy's pedantic lints with `-D warnings` (`[workspace.lints]` in [Cargo.toml](../../Cargo.toml)). `unsafe_code` is denied; the one exception is in `ui::console` (see [the desktop app](../architecture/modules/ui.md)).
- Money:
  - Never use `f64` for money. Use `Money`, which holds signed `i64` cents and a `Currency` (positive = money in).
  - Parse typed amounts with `Money::parse` (it refuses more than two decimal places). Plaid amounts are converted in one place, `services::plaid`, which flips the sign.
  - Config amounts are TOML strings (`"250.00"`), never TOML floats.
- Dates and time:
  - Take a `Clock`; never call `Timestamp::now()` or read the system zone outside `main.rs`. `Clock::today()` is the date in the configured zone, not UTC.
  - Periods are half-open `[start, end)`. Week labels use the ISO week containing the week's Thursday, so Monday-start weeks match ISO exactly and Sunday-start weeks still get distinct labels.
- Secrets are `Secret`; reveal the value only at the call that needs it. Log through `tracing`, whose output goes through the redactor.
- Check style before committing:

```sh
cargo fmt --all --check
scripts/capped.sh cargo clippy --all-targets --all-features --locked -- -D warnings
```

- Errors are one type, `goldman::Error` (see [error handling](architecture.md#design-decisions)). Nothing enforces the money, time, or secret rules above; review for them.

## Configuration and environment

User-facing details (keys, defaults, precedence, secrets) are in the user guide's [Configuration](../user-guide/index.md#configuration) section. Inspect a configuration with:

```sh
cargo run -- config show
cargo run -- --config ./dev.toml config show
```

For development, keep a sandbox config outside the repository (or in an ignored path), run `cargo run -- server --config ./dev.toml` with `[server] port` set to a free port, and connect a client to it with its own `XDG_CONFIG_HOME`. Export `PLAID_CLIENT_ID` and `PLAID_SECRET` from `pass` (`export PLAID_SECRET="$(pass show plaid/secret_sandbox)"`), or name the entries in `[secrets]`. `.gitignore` already excludes `token.json`, `*.db`, `.env`, `*.pem`, and `*-key.json`.

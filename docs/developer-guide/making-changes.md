# How to make changes

Part of the [goldman developer guide](../DEVELOPER_GUIDE.md).

- [Add a config key](#add-a-config-key)
- [Add a secret](#add-a-secret)
- [Add a CLI command](#add-a-cli-command)
- [Add an API endpoint](#add-an-api-endpoint)
- [Change the database schema](#change-the-database-schema)
- [Add a rule field](#add-a-rule-field)
- [Add a `Tx` method](#add-a-tx-method)
- [Add a storage backend](#add-a-storage-backend)
- [Add a report section](#add-a-report-section)
- [Add an alert kind](#add-an-alert-kind)
- [Add a desktop app view](#add-a-desktop-app-view)
- [Add a bridge command](#add-a-bridge-command)
- [Add a dependency](#add-a-dependency)

## Add a config key

1. Add the field to the right struct in [`config/mod.rs`](../../crates/goldman/src/config/mod.rs) (`Config`, `PlaidConfig`, `AlertsConfig`, `EmailConfig`, ...).
2. Read it in its table's function in [`config/load.rs`](../../crates/goldman/src/config/load.rs) (`alerts`, `email`, ...) with `t.get(p, "<key>", <default>, <converter>)`.
   - If no converter fits, write one beside the others (`int`, `boolean`, `positive_money`, ...). Its error message completes "`<table>.<key>` ...".
   - A key that no `t.get` reads is already refused as unknown.
   - `[schedule]` is kept as written and read by `server::schedule::Schedule::from_table`.
3. Add it to `render` in [`config/render.rs`](../../crates/goldman/src/config/render.rs), so `config show` prints it and the output still loads back.
4. If the server's jobs need it, carry it in `server::services::Settings` (`Settings::from_config`).
5. Test in [`tests/unit/config/load.rs`](../../crates/goldman/tests/unit/config/load.rs):
   - the default (`a_missing_default_file_gives_defaults`);
   - a loaded value (`a_full_file_is_loaded`);
   - an invalid value (a case in `invalid_values_are_refused_naming_the_key_and_file`);
   - the rendering (`render_matches_the_python_output_for_defaults`, `rendered_config_loads_back_to_the_same_settings`).
6. Document it in the user guide: the example `config.toml` and the [Config keys](../user-guide/configuration.md#config-keys) table.

## Add a secret

1. Add a variant to `SecretName` in [`secrets.rs`](../../crates/goldman/src/secrets.rs). Then add it to:
   - `SecretName::ALL`;
   - `as_str`: its `[secrets]` key, such as `smtp-password`;
   - `env_var`: its environment variable;
   - `is_multiline`, if its pass entry is more than one line.

   `[secrets]` then accepts the key, and `config show` lists the secret.
2. Resolve it where it is used with `Secrets::resolve` (the environment variable, then the pass entry `[secrets]` names).
   - In the server that is a method of `SystemBackend` in [`server/services/system.rs`](../../crates/goldman/src/server/services/system.rs). It resolves secrets each time it is asked, so a locked password store fails one request or job instead of the start.
   - Pass the `Secret` along and call `expose()` only at the call that needs the value.
3. Add the row to the user guide's [Secrets](../user-guide/configuration.md#secrets) table.

## Add a CLI command

1. Add a variant to `Command`, or to a subcommand enum such as `BudgetCommand`, in [`cli/args.rs`](../../crates/goldman/src/cli/args.rs) with clap's derive attributes, and its arm in [`cli/dispatch.rs`](../../crates/goldman/src/cli/dispatch.rs). Put the work in the file of its group (`read.rs`, `write.rs`, `review.rs`, `link.rs`, `admin.rs`, `connect.rs`).
2. Every command but `server` is a client: if it reads or writes the server's data, add an API endpoint (next recipe) and call it with `ctx.call(|c| c.get(...))` (or `post`, `put`, `delete`, `upload`).
   - Print with `ctx.print` and `ctx.eprint`.
   - Return an `Error` to print `error: <message>` and exit 1.
3. Test in [`tests/unit/cli/`](../../crates/goldman/tests/unit/cli) with `Machine`:
   - Use `Machine::connected()`, or `connected_with(ops)` for commands that need Plaid or mail, with `ScriptedOps` from `tests/fakes/ops.rs`.
   - It runs `cli::run_with` over `MemFs`, `FakeHost`, and `RouterRemote`, the real router over `MemoryDb`, so the arguments, output, exit code, and API calls are tested without a socket.
4. Document it under [Reference](../user-guide/reference.md#reference) in the user guide.

## Add an API endpoint

1. Write the handler in the file of its group in [`server/api/`](../../crates/goldman/src/server/api) as `async fn name<D: Store>(State(state): State<AppState<D>>, ...) -> Result<Json<Value>, ApiError>`.
   - Take a JSON body with `Body<T>` and query parameters with `Params<T>` (both answer 400 when they don't parse).
   - Do the storage work inside `blocking(...)` with one `Tx` from `state.db.begin()`.
   - An `Error` becomes the status and `code` of the error table in [server](../architecture/modules/server.md#errors).
2. Route it under `/api/v2/` in `router` in [`server/api/mod.rs`](../../crates/goldman/src/server/api/mod.rs); the token check and the version headers apply to every route.
3. A write announces itself: `state.events.send(Event::...)`, adding a variant to `Event` in `server/api/events.rs` if none fits.
4. If it needs a secret or the network:
   - add a method to `Operations` in `server/services/operations.rs`;
   - implement it there on `Services` through the `Backend` (a long body goes in its concern's file);
   - call it from the handler with `ops(&state)?` (as in `server/api/operations.rs`; a server without it answers 503);
   - add it to `ScriptedOps` in `tests/fakes/ops.rs`.
5. Test it in [`tests/unit/server/api.rs`](../../crates/goldman/tests/unit/server/api.rs) (`Api::start()`, or `Api::start_with(ops)`), and what `Services` does in `tests/unit/server/services.rs` with the fake `Backend`.
6. Add it to the API tables in [server](../architecture/modules/server.md#http-api).

## Change the database schema

1. Add `crates/goldman/migrations/NNN_<what>.sql` with the next number (no gaps; lowercase names) and list it in `MIGRATIONS` in [`storage/mod.rs`](../../crates/goldman/src/storage/mod.rs); a test fails if a file is missing from the list. Never edit a migration that has been released: databases already at that version won't rerun it.
2. To change a view, `DROP VIEW` and `CREATE VIEW` it (and the views that read it, from the bottom up) in the new file, and update the views table in the user guide's [Querying your data](../user-guide/querying-your-data.md#querying-your-data).
3. Update the record in `domain/model.rs`, the contracts of the affected `Tx` methods in `storage/tx.rs`, and both backends: the SQL and the row readers (`to_*`) in `storage/sqlite.rs`, and `storage/memory.rs`.
4. Add or change cases in `tests/cases/conformance.rs`; they run on both backends.
5. Update the schema table in [storage](../architecture/modules/storage.md#schema).
6. Make the fixtures follow:
   - Raise `LATEST` in `tests/integration/storage.rs`, and the version in the name of the pre-upgrade copy in `tests/integration/upgrade.rs`.
   - If the migration moves data the Python build wrote, put it back in `dump_as_python` (`tests/support/dump.rs`) rather than editing a golden `expected.json`.
   - Don't add a dump to `tests/fixtures/python-db/`; the Python dumps stop at v09.
   - For the golden fixtures, see the note under [Golden tests](testing.md#golden-tests).

## Add a rule field

1. Add the value to `RuleField` (`text_enum!` in `domain/model.rs`) and to the `CHECK` on `rule_conditions.field` through a new migration (SQLite can't alter a `CHECK`: create a new table, copy, drop, rename, as migration 008 did for `rules`).
2. In `domain/matching.rs`, give `Subject` the text to match, from a transaction and from a `Sample` (`None` when the sample lacks it), and read it in `Check::holds`. Pass anything a transaction doesn't hold through `rule_matches` (as `account_name` is).
3. If a sample can carry it, add it to `Sample`, to `TestBody` in `server/api/manage.rs`, and to `goldman rules test`.
4. Add it to `FIELDS` and `TEXT_FIELDS` in `cli/conditions.rs`, to `FIELDS` in `ui/js/rules.js` (and, if a sample can carry it, to the sample inputs in `ui/js/rule-dialog.js`), and to the user guide's [Rules](../user-guide/categorizing.md#rules).
5. Add cases to `tests/cases/classify.rs`.

## Add a `Tx` method

1. Declare it on `Tx` in [`storage/tx.rs`](../../crates/goldman/src/storage/tx.rs) with its contract as the doc comment (the rules every method follows are in the module docs). A method that other methods can answer can be a default method, like `is_superseded`.
2. Write the case first, in `backend_cases!` in `tests/cases/conformance.rs`, then implement it in `SqliteTx` (`storage/sqlite.rs`) and `MemoryTx` (`storage/memory.rs`) until it passes in both targets (`unit` runs it on `MemoryDb`, `integration` on a SQLite file).

## Add a storage backend

1. Implement `Database` and `Tx` from `storage/tx.rs`, every method to its contract.
2. Run the shared cases on it: `backend_cases!` in `tests/unit/backends.rs` and `tests/integration/backends.rs` binds `$db` to one backend per target.
   - Give the new backend a binding, in `integration` if it touches the disk or the network (the guard keeps them out of `unit`).
   - It is done when `tests/cases/` passes unchanged.
3. Wire it in where SQLite is used now:
   - The server opens `SqliteDb` in `RunningServer::start` (`server/mod.rs`) and for its `Services` in `cli/serve.rs`.
   - The database file's operations (`db path`, `db migrate`, `db backup`, `db shell` queries, `db backup --download`) go through `Maintenance` (`SqliteMaintenance` in `server/api/admin.rs`).
   - Outside tools read the SQLite views, so a backend that replaces SQLite must provide the same views (names and columns).

## Add a report section

1. Add a field to `ReportData`.
2. Fill it in `build_report`.
3. Pass it to the templates in `render_report`.
4. Render it in both templates.
5. Update the golden expectations by hand (see [Golden tests](testing.md#golden-tests)).
6. Update the user guide's [Reports](../user-guide/reports.md#reports).

## Add an alert kind

1. Add a struct with a `key` (and `covers`, if it stands for other keys).
2. Add a variant of `Alert`, with arms in `Alert::key` and `Alert::covers`.
3. Evaluate it in `evaluate_alerts`.
4. Add its kind to `ALERT_KINDS`, so `GET /alerts` and `alerts list` show it.
5. Render it in `render_alert`.
6. Document it in the user guide's [Alerts](../user-guide/alerts.md#alerts).

## Add a desktop app view

[`views/alerts.js`](../../crates/goldman/ui/js/views/alerts.js) is the smallest real example.

1. Add `ui/js/views/<name>.js`, exporting an object with `id`, `title`, `icon`, `needsServer`, and `mount(root, app, options)`, and, if needed, `refresh()`, `focus()`, `unmount()`, `commands`, and `can(id)`.
2. In [`ui/js/main.js`](../../crates/goldman/ui/js/main.js): import it, add it to `VIEWS` and to a group in `NAV`, add `"view.<name>"` to `COMMANDS`, and to `NEEDS_SERVER` if it needs the server. Its icon comes from `ui/js/icons.js` (only if it is a new one).
3. In [`ui/keys.rs`](../../crates/goldman/src/ui/keys.rs), add a `global("view.<name>", ...)` entry to `COMMANDS`, and an `in_view("<name>", ...)` entry for each command of the view.
4. For each API call the page makes that isn't allowed yet, add it to `ALLOWED` in [`ui/bridge.rs`](../../crates/goldman/src/ui/bridge.rs). Without it the call fails as `refused`.
5. Test and check the view:
   - Test the keys in `tests/unit/ui/keys.rs` and the allowed calls in `tests/unit/ui/bridge.rs`.
   - Put the view's sums and formatting in functions that `tests/js/` can test ([Testing](../DEVELOPER_GUIDE.md#testing)).
   - For the view itself, build, then look at it in the [harness](../DEVELOPER_GUIDE.md#run-the-desktop-app-in-a-headless-harness).
   - Run `scripts/capped.sh scripts/ci-check.sh`.
6. Keep it accessible, as [the `ui` module](../architecture/modules/ui.md#shared-frontend-pieces) says: `data-focus` keys on redrawn controls, a `label` on every chart, `data-row-tip` for a cell's tooltip, `tabindex` on other elements with informative tooltips, `announce` for counts and loading, and the `--*-text` tokens for colored words.
7. Describe the view in the [user guide](../USER_GUIDE.md).

Forgetting step 3 breaks silently: the view shows in the sidebar, but no key or palette entry opens it.

## Add a bridge command

You need one only when the page must do something on this machine. To call another API endpoint, add it to `ALLOWED` (step 4 above) instead.

1. Add a method to `Bridge` in [`ui/bridge.rs`](../../crates/goldman/src/ui/bridge.rs), so it can be tested without a window.
2. In [`ui/app.rs`](../../crates/goldman/src/ui/app.rs), add a `#[tauri::command]` function that calls it, and list it in `tauri::generate_handler!`.
3. Add its name to `COMMANDS` in [`build.rs`](../../crates/goldman/build.rs).
4. Add `allow-<command-with-hyphens>` to [`capabilities/main.json`](../../crates/goldman/capabilities/main.json), or to `link.json` for the Link window.
5. Call it from the page with `invoke("<command>", args)` (`ui/js/tauri.js`).
6. Test the method in `tests/unit/ui/bridge.rs`, add the row to the [command table](../architecture/modules/ui.md#commands), and run `scripts/capped.sh scripts/ci-check.sh`.

Without steps 3 and 4 the build succeeds and the page's `invoke` is refused at run time.

## Add a dependency

For the Rust crate:

1. Add it to [`crates/goldman/Cargo.toml`](../../crates/goldman/Cargo.toml). The existing entries turn default features off where they can and name the ones used. A crate only the app needs is `optional = true` and listed in the `ui` feature; a platform-specific one goes under its `[target.'cfg(...)'.dependencies]` table.
2. Build, and commit the updated `Cargo.lock`: CI builds with `--locked`.
3. Build without the app too: `scripts/capped.sh cargo build --no-default-features`.
4. Run `scripts/capped.sh scripts/ci-check.sh`, and `scripts/windows-check.sh clippy` if the crate touches the operating system.
5. Only if it needs a system library: add the package to the `apt-get` lines in both workflows and to [Getting started](../DEVELOPER_GUIDE.md#getting-started). The `.deb`'s `Depends` is read from the binary.

For the relay, run `uv add --directory relay <package>` and commit `pyproject.toml` and `uv.lock`; the Cloud Run build installs from the lock file.

For the frontend, there is no package manager: copy the published file into `ui/vendor/`, record its version, source, license, and SHA-256 in [`vendor/README.md`](../../crates/goldman/ui/vendor/README.md), and load it from `index.html`. The content security policy refuses anything loaded from the network.

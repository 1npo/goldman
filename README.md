# goldman

A personal finance tool for a home Linux server: it pulls your bank and card transactions through Plaid, sorts them into budget categories, and emails you reports and budget alerts.

> Experimental: under active development. Only `--version`, `--help`, and `goldman config show` exist so far.

## Usage

```sh
goldman --version
# goldman 0.1.0
```

Linking accounts, budgets, reports, and alerts arrive in later releases. See the [user guide](docs/user-guide.md) for what works today.

## Install

Prerequisites: Python 3.13+ and [uv](https://docs.astral.sh/uv/).

```sh
git clone https://github.com/1npo/goldman.git
cd goldman
uv tool install .
```

## Goals and status

goldman is built for one household on one home server. It stores data locally in SQLite and does not try to be a hosted or multi-user service.
Status: experimental. Maintained by Nick OMalley as a solo hobby project.

## Documentation

For users, in the [user guide](docs/user-guide.md):

- [Overview](docs/user-guide.md#overview)
- [Installation](docs/user-guide.md#installation)
- [Configuration](docs/user-guide.md#configuration)
- [Reference](docs/user-guide.md#reference)

For contributors, in the [developer guide](docs/developer-guide.md):

- [Getting started](docs/developer-guide.md#getting-started)
- [How to make changes](docs/developer-guide.md#how-to-make-changes)
- [Testing](docs/developer-guide.md#testing)
- [Code conventions](docs/developer-guide.md#code-conventions)

## License

MIT. See [LICENSE](LICENSE).

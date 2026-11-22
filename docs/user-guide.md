# goldman user guide

## Contents

- [Overview](#overview)
- [Installation](#installation)
- [Reference](#reference)

## Overview

goldman tracks your spending from bank and card accounts and tells you when you are near a budget. Key concepts:

| Term | Meaning |
|---|---|
| Item | One login at one institution in Plaid. It covers one or more accounts. |
| Category | A budget bucket such as Groceries. Transfers and card payments are excluded from spending. |
| Budget | A spending cap for a category over a day, week, month, quarter, or year. |
| Report | An emailed summary of spending for a period. |
| Alert | An email sent when spending crosses a share of a budget, or a single charge is large. |

Only `--version` and `--help` are implemented in this release. The commands that link accounts, set budgets, and send reports and alerts are not written yet.

## Installation

Prerequisites: Python 3.13+ and [uv](https://docs.astral.sh/uv/).

Install from a checkout:

```sh
git clone https://github.com/1npo/goldman.git
cd goldman
uv tool install .
goldman --version
```

Expected output:

```text
goldman 0.1.0
```

Upgrade by pulling and reinstalling:

```sh
git pull
uv tool install --reinstall .
```

Uninstall:

```sh
uv tool uninstall goldman
```

## Reference

### `goldman`

```sh
goldman [OPTIONS] [COMMAND]
```

With no command, goldman prints its help and exits 0. A terminal TUI will replace this later.

| Option | Description |
|---|---|
| `--version` | Print `goldman <version>` and exit. |
| `--help` | Show usage and the list of commands, then exit. |

No commands are registered yet.

"""Terminal output shared by the CLI commands."""

import json
import sys
from collections.abc import Sequence
from typing import Any

import typer
from rich.console import Console
from rich.table import Table


def table(
    headers: Sequence[str], rows: Sequence[Sequence[str]], right: Sequence[int] = ()
) -> None:
    """Print a table: a rich table on a terminal, aligned plain text otherwise.

    `right` lists the columns (by index) to right-align, such as amounts.
    """
    if sys.stdout.isatty():
        rich_table = Table()
        for i, header in enumerate(headers):
            rich_table.add_column(header, justify='right' if i in right else 'left')
        for row in rows:
            rich_table.add_row(*row)
        Console().print(rich_table)
        return
    widths = [max(len(r[i]) for r in [headers, *rows]) for i in range(len(headers))]
    for row in [headers, *rows]:
        cells = [
            cell.rjust(w) if i in right else cell.ljust(w)
            for i, (cell, w) in enumerate(zip(row, widths, strict=True))
        ]
        typer.echo('  '.join(cells).rstrip())


def print_json(data: Any) -> None:
    typer.echo(json.dumps(data, indent=2))

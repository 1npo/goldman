import sys
from importlib.metadata import version

import typer

app = typer.Typer(
    name='goldman',
    help='Personal finance: Plaid transactions, budgets, alerts, and reports.',
    invoke_without_command=True,
    add_completion=False,
)


def _show_version(value: bool) -> None:
    if value:
        typer.echo(f'goldman {version("goldman")}')
        raise typer.Exit()


@app.callback()
def root(
    ctx: typer.Context,
    show_version: bool = typer.Option(
        False,
        '--version',
        callback=_show_version,
        is_eager=True,
        help='Show the version and exit.',
    ),
) -> None:
    if ctx.invoked_subcommand is not None:
        return
    if sys.stdout.isatty():
        typer.echo('The interactive TUI is not built yet. Showing help instead.\n')
    typer.echo(ctx.get_help())


def main() -> None:
    app()

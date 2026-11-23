"""Build the real database, service, and app for `goldman` / `goldman tui`."""

import contextlib
import io
import logging
from collections.abc import Mapping

from goldman.app import container
from goldman.app.config import Config
from goldman.app.tui.app import GoldmanApp
from goldman.app.tui.service import TuiService

log = logging.getLogger(__name__)


def build_app(config: Config) -> GoldmanApp:
    db = container.build_database(config)
    clock = container.build_clock(config)

    def check_alerts() -> None:
        from goldman.app.alerts_cli import check_alerts as check

        out = io.StringIO()
        try:
            with contextlib.redirect_stdout(out), contextlib.redirect_stderr(out):
                check(config, db, clock, quiet=True)
        except Exception:  # alerts must never break re-categorizing
            log.exception('alert check failed')
        if out.getvalue().strip():
            log.info('alerts: %s', out.getvalue().strip())

    service = TuiService(
        db,
        clock,
        environment=config.plaid.environment,
        week_start=config.week_start,
        min_confidence=config.classification.min_confidence,
        on_categorized=check_alerts,
    )
    return GoldmanApp(service)


def launch(config: Config, environ: Mapping[str, str]) -> None:
    build_app(config).run()

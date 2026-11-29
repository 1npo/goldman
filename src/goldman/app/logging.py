"""Logging to stderr, with every registered secret replaced by `***`."""

import logging
import os
import sys
import traceback
from collections.abc import Mapping
from typing import TextIO

from goldman.core.secrets import redact

_HANDLER_MARK = '_goldman_handler'


class _CurrentStderr:
    """Writes to whatever `sys.stderr` is at write time (test runners swap it)."""

    def write(self, text: str) -> int:
        return sys.stderr.write(text)

    def flush(self) -> None:
        sys.stderr.flush()


class RedactingFilter(logging.Filter):
    """Render each record's message, traceback, and stack now, with secrets redacted."""

    def filter(self, record: logging.LogRecord) -> bool:
        record.msg = redact(record.getMessage())
        record.args = None
        if record.exc_info and not record.exc_text:
            record.exc_text = ''.join(
                traceback.format_exception(*record.exc_info)
            ).rstrip()
        if record.exc_text:
            record.exc_text = redact(record.exc_text)
        if record.stack_info:
            record.stack_info = redact(record.stack_info)
        return True


def _level(name: str) -> int:
    numeric = logging.getLevelNamesMapping().get(name.upper())
    if numeric is None:
        raise ValueError(f'Unknown log level: {name!r}')
    return numeric


def configure_logging(
    level: str,
    *,
    goldman_level: str | None = None,
    environ: Mapping[str, str] = os.environ,
    stream: TextIO | None = None,
) -> None:
    """Send log records to `stream` (stderr) through the redacting filter.

    `goldman_level` sets a different level for goldman's own loggers, so a command
    can show goldman's INFO lines without httpx's and the SDKs' too.

    Under systemd (`JOURNAL_STREAM` set) lines carry no timestamp, because the
    journal adds its own. Calling this again replaces goldman's handler and leaves
    any other root handlers alone.
    """
    numeric = _level(level)
    own = _level(goldman_level) if goldman_level else logging.NOTSET

    fmt = '%(levelname)s %(name)s: %(message)s'
    if 'JOURNAL_STREAM' not in environ:
        fmt = '%(asctime)s ' + fmt
    handler = logging.StreamHandler(stream or _CurrentStderr())
    handler.setFormatter(logging.Formatter(fmt))
    handler.addFilter(RedactingFilter())
    setattr(handler, _HANDLER_MARK, True)

    root = logging.getLogger()
    for old in [h for h in root.handlers if getattr(h, _HANDLER_MARK, False)]:
        root.removeHandler(old)
    root.addHandler(handler)
    root.setLevel(numeric)
    logging.getLogger('goldman').setLevel(own)

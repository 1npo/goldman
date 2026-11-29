import io
import logging

import pytest

from goldman.app.logging import configure_logging
from goldman.core.secrets import Secret
from tests.fakes.plaid import FAKE_ACCESS_TOKEN

SECRET_VALUE = FAKE_ACCESS_TOKEN


@pytest.fixture
def stream():
    stream = io.StringIO()
    configure_logging('DEBUG', environ={}, stream=stream)
    return stream


@pytest.fixture
def secret():
    return Secret(SECRET_VALUE)


class TestConfigureLogging:
    def test_percent_args_are_redacted(self, stream, secret):
        logging.getLogger('goldman.t').info('token %s', secret.reveal())

        assert SECRET_VALUE not in stream.getvalue()
        assert 'token ***' in stream.getvalue()

    def test_fstring_message_is_redacted(self, stream, secret):
        logging.getLogger('goldman.t').warning(f'token {secret.reveal()} leaked')

        assert SECRET_VALUE not in stream.getvalue()
        assert 'token *** leaked' in stream.getvalue()

    def test_exception_message_in_args_is_redacted(self, stream, secret):
        error = RuntimeError(f'bad token {secret.reveal()}')

        logging.getLogger('goldman.t').error('failed: %s', error)

        assert SECRET_VALUE not in stream.getvalue()
        assert 'failed: bad token ***' in stream.getvalue()

    def test_logged_traceback_is_redacted(self, stream, secret):
        try:
            raise RuntimeError(f'bad token {secret.reveal()}')
        except RuntimeError:
            logging.getLogger('goldman.t').exception('sync failed')

        output = stream.getvalue()
        assert SECRET_VALUE not in output
        assert 'RuntimeError: bad token ***' in output

    def test_stack_info_is_redacted(self, stream, secret):
        value = secret.reveal()

        logging.getLogger('goldman.t').info('here %s', value, stack_info=True)

        assert SECRET_VALUE not in stream.getvalue()

    def test_secret_created_after_configuring_is_redacted(self, stream):
        later = Secret('created-after-configure-123')

        logging.getLogger('goldman.t').info('v=%s', later.reveal())

        assert 'created-after-configure-123' not in stream.getvalue()

    def test_level_filters_lower_records(self):
        stream = io.StringIO()
        configure_logging('WARNING', environ={}, stream=stream)

        logging.getLogger('goldman.t').info('quiet')
        logging.getLogger('goldman.t').warning('loud')

        assert 'quiet' not in stream.getvalue()
        assert 'WARNING goldman.t: loud' in stream.getvalue()

    def test_lowercase_level_is_accepted(self):
        configure_logging('debug', environ={}, stream=io.StringIO())

        assert logging.getLogger().level == logging.DEBUG

    def test_unknown_level_raises_value_error(self):
        with pytest.raises(ValueError):
            configure_logging('LOUD', environ={}, stream=io.StringIO())

    def test_without_journal_lines_start_with_timestamp(self):
        stream = io.StringIO()
        configure_logging('INFO', environ={}, stream=stream)

        logging.getLogger('goldman.t').info('hello')

        assert stream.getvalue()[:2] == '20'

    def test_under_journal_lines_have_no_timestamp(self):
        stream = io.StringIO()
        configure_logging('INFO', environ={'JOURNAL_STREAM': '8:1234'}, stream=stream)

        logging.getLogger('goldman.t').info('hello')

        assert stream.getvalue() == 'INFO goldman.t: hello\n'

    def test_default_stream_is_stderr_at_write_time(self, capsys):
        configure_logging('INFO', environ={'JOURNAL_STREAM': '1:1'})

        logging.getLogger('goldman.t').info('to stderr')

        assert capsys.readouterr().err == 'INFO goldman.t: to stderr\n'

    def test_goldman_level_applies_to_goldman_loggers_only(self):
        stream = io.StringIO()
        configure_logging('WARNING', goldman_level='INFO', environ={}, stream=stream)

        logging.getLogger('goldman.t').info('ours')
        logging.getLogger('httpx2').info('theirs')

        assert 'ours' in stream.getvalue()
        assert 'theirs' not in stream.getvalue()

    def test_goldman_level_resets_on_the_next_call(self):
        configure_logging('WARNING', goldman_level='INFO', environ={})
        stream = io.StringIO()
        configure_logging('WARNING', environ={}, stream=stream)

        logging.getLogger('goldman.t').info('quiet now')

        assert stream.getvalue() == ''

    def test_calling_twice_keeps_one_handler_and_others_untouched(self):
        other = logging.NullHandler()
        logging.getLogger().addHandler(other)
        before = len(logging.getLogger().handlers)

        configure_logging('INFO', environ={}, stream=io.StringIO())
        configure_logging('INFO', environ={}, stream=io.StringIO())

        root_handlers = logging.getLogger().handlers
        assert other in root_handlers
        assert len(root_handlers) == before + 1

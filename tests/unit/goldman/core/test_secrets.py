import copy

import pytest

from goldman.core.secrets import MIN_REDACT_CHARS, Secret, redact


class TestSecret:
    def test_repr_hides_value(self):
        assert repr(Secret('repr-hides-value-123')) == "Secret('***')"

    def test_str_hides_value(self):
        assert str(Secret('str-hides-value-123')) == "Secret('***')"

    def test_fstring_hides_value(self):
        secret = Secret('fstring-hides-value-123')

        assert 'fstring-hides' not in f'token={secret}'

    def test_repr_of_container_hides_value(self):
        assert 'container-hides' not in repr({'k': [Secret('container-hides-123')]})

    def test_reveal_returns_value(self):
        assert Secret('reveal-me-123').reveal() == 'reveal-me-123'

    def test_equal_values_are_equal(self):
        assert Secret('same-value-123') == Secret('same-value-123')

    def test_different_values_are_not_equal(self):
        assert Secret('value-one-123') != Secret('value-two-123')

    def test_not_equal_to_plain_string(self):
        assert Secret('plain-string-123') != 'plain-string-123'

    def test_is_unhashable(self):
        with pytest.raises(TypeError):
            hash(Secret('unhashable-123'))

    def test_deepcopy_keeps_value(self):
        assert copy.deepcopy(Secret('deepcopy-123')).reveal() == 'deepcopy-123'

    def test_non_string_raises_type_error(self):
        with pytest.raises(TypeError):
            Secret(12345678)  # type: ignore[arg-type]


class TestRedact:
    def test_replaces_every_occurrence_of_a_created_secret(self):
        Secret('redact-every-occurrence')

        result = redact('a redact-every-occurrence b redact-every-occurrence')

        assert result == 'a *** b ***'

    def test_longer_secret_wins_over_its_prefix(self):
        Secret('overlap-secret')
        Secret('overlap-secret-longer')

        assert redact('x overlap-secret-longer y') == 'x *** y'

    def test_short_values_are_not_redacted(self):
        short = 'q' * (MIN_REDACT_CHARS - 1)
        Secret(short)

        assert redact(f'say {short}') == f'say {short}'

    def test_text_without_secrets_is_unchanged(self):
        assert redact('nothing to hide here') == 'nothing to hide here'

"""A wrapper that keeps secret values out of reprs, strings, and logs.

Every `Secret` registers its value when it is created, and `redact()` replaces
registered values with `***`. The logging filter in `goldman.app.logging` calls
`redact()` on every record, so any code that builds a `Secret`, in any layer,
gets log redaction without extra wiring.
"""

import hmac
import threading

MIN_REDACT_CHARS = 6
"""Values shorter than this are not redacted, to avoid mangling unrelated text."""

_lock = threading.Lock()
_registered: set[str] = set()
_ordered: tuple[str, ...] = ()


def _register(value: str) -> None:
    global _ordered
    if len(value) < MIN_REDACT_CHARS:
        return
    with _lock:
        if value not in _registered:
            _registered.add(value)
            _ordered = tuple(sorted(_registered, key=len, reverse=True))


def redact(text: str) -> str:
    """Replace every registered secret value in `text` with `***`."""
    for value in _ordered:
        if value in text:
            text = text.replace(value, '***')
    return text


class Secret:
    """A secret string. `repr` and `str` give `Secret('***')`; `reveal()` gives the value.

    Secrets compare by value (in constant time) and are unhashable, so they cannot
    end up as dict keys or set members by accident.
    """

    __slots__ = ('_value',)

    def __init__(self, value: str):
        if not isinstance(value, str):
            raise TypeError(f'Secret needs a str, not {type(value).__name__}')
        self._value = value
        _register(value)

    def reveal(self) -> str:
        return self._value

    def __repr__(self) -> str:
        return "Secret('***')"

    __str__ = __repr__

    def __eq__(self, other: object) -> bool:
        if not isinstance(other, Secret):
            return NotImplemented
        return hmac.compare_digest(self._value.encode(), other._value.encode())

    __hash__ = None  # type: ignore[assignment]

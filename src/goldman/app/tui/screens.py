"""Modal screens: pick from a list, type a line, confirm a rule."""

from dataclasses import dataclass
from typing import ClassVar

from textual.app import ComposeResult
from textual.binding import Binding
from textual.containers import Vertical
from textual.screen import ModalScreen
from textual.widgets import Input, Label, OptionList
from textual.widgets.option_list import Option


@dataclass(frozen=True, slots=True)
class Choice[T]:
    label: str
    value: T


class PickScreen[T](ModalScreen[T | None]):
    """A list to pick one item from. Dismisses with the value, or None on Escape."""

    BINDINGS: ClassVar[list[Binding]] = [Binding('escape', 'cancel', 'Cancel')]
    DEFAULT_CSS = """
    PickScreen { align: center middle; }
    PickScreen > Vertical {
        width: 50; height: auto; max-height: 24;
        border: round $accent; background: $surface; padding: 0 1;
    }
    PickScreen OptionList { height: auto; max-height: 20; }
    """

    def __init__(self, title: str, choices: list[Choice[T]]):
        super().__init__()
        self._title = title
        self._choices = choices

    def compose(self) -> ComposeResult:
        with Vertical():
            yield Label(self._title)
            yield OptionList(
                *[Option(c.label, id=str(n)) for n, c in enumerate(self._choices)]
            )

    def on_option_list_option_selected(self, event: OptionList.OptionSelected) -> None:
        self.dismiss(self._choices[int(event.option.id or 0)].value)

    def action_cancel(self) -> None:
        self.dismiss(None)


class PromptScreen(ModalScreen[str | None]):
    """One line of text. Dismisses with the text (possibly empty), or None on Escape."""

    BINDINGS: ClassVar[list[Binding]] = [Binding('escape', 'cancel', 'Cancel')]
    DEFAULT_CSS = """
    PromptScreen { align: center middle; }
    PromptScreen > Vertical {
        width: 60; height: auto; border: round $accent;
        background: $surface; padding: 0 1;
    }
    """

    def __init__(self, title: str, value: str = '', placeholder: str = ''):
        super().__init__()
        self._title = title
        self._value = value
        self._placeholder = placeholder

    def compose(self) -> ComposeResult:
        with Vertical():
            yield Label(self._title)
            yield Input(self._value, placeholder=self._placeholder)

    def on_input_submitted(self, event: Input.Submitted) -> None:
        self.dismiss(event.value)

    def action_cancel(self) -> None:
        self.dismiss(None)


class HelpScreen(ModalScreen[None]):
    BINDINGS: ClassVar[list[Binding]] = [
        Binding('escape', 'close', 'Close'),
        Binding('question_mark', 'close', 'Close'),
        Binding('q', 'close', 'Close'),
    ]
    DEFAULT_CSS = """
    HelpScreen { align: center middle; }
    HelpScreen > Vertical {
        width: 64; height: auto; border: round $accent;
        background: $surface; padding: 1 2;
    }
    """

    def __init__(self, text: str):
        super().__init__()
        self._text = text

    def compose(self) -> ComposeResult:
        with Vertical():
            yield Label(self._text)

    def action_close(self) -> None:
        self.dismiss(None)

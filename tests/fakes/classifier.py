"""A `Classifier` that answers from a script and records what it was asked."""

from collections.abc import Sequence

from goldman.core.errors import ClassificationError
from goldman.core.models import Account, Transaction, TransactionCategory
from goldman.core.ports import ClassifierResult


class FakeClassifier:
    """Answers by merchant (or name), else with `default`.

    A script value is a `ClassifierResult` or a `ClassificationError` to raise.
    """

    def __init__(
        self,
        script: dict[str, ClassifierResult | ClassificationError] | None = None,
        default: ClassifierResult | ClassificationError | None = None,
    ):
        self.script = script or {}
        self.default = default or ClassificationError('no answer scripted')
        self.asked: list[str] = []

    def classify(
        self,
        txn: Transaction,
        categories: Sequence[TransactionCategory],
        account: Account,
    ) -> ClassifierResult:
        key = txn.merchant_name or txn.name
        self.asked.append(key)
        answer = self.script.get(key, self.default)
        if isinstance(answer, ClassificationError):
            raise answer
        return answer

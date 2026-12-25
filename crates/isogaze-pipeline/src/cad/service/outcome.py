import json
from pathlib import Path

REFUSED = 65
ALTERED_PACKAGES = 66


class Refusal(SystemExit):
    def __init__(self, message, status):
        super().__init__(status)
        self.message = message


def refuse(message, status=REFUSED):
    Path("/work/refusal.json").write_text(json.dumps({"message": message}))
    raise Refusal(message, status)

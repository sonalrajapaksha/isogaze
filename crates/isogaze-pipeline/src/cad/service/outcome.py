import json
import sys
from pathlib import Path

REFUSED = 65
ALTERED_PACKAGES = 66


def refuse(message, status=REFUSED):
    Path("/work/refusal.json").write_text(json.dumps({"message": message}))
    sys.exit(status)

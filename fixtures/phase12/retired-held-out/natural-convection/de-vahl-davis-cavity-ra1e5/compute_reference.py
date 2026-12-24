import json
from pathlib import Path


def main():
    refs = json.loads((Path(__file__).parent / "reference.json").read_text(encoding="utf-8"))
    assert abs(refs[0]["value"] - 4.519) < 1e-9
    print("OK", 4.519)


if __name__ == "__main__":
    main()

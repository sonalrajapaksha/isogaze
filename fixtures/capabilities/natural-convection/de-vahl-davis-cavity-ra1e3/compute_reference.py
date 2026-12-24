import json
from pathlib import Path


def main():
    refs = json.loads((Path(__file__).parent / "reference.json").read_text(encoding="utf-8"))
    assert abs(refs[0]["value"] - 1.118) < 1e-9
    print("OK", 1.118)


if __name__ == "__main__":
    main()

import json
from pathlib import Path


def main():
    dlx = 2.36e-5 * 0.1 * 120.0
    refs = json.loads((Path(__file__).parent / "reference.json").read_text(encoding="utf-8"))
    assert abs(refs[0]["value"] - dlx) / dlx < 1e-6
    print("OK", round(dlx, 8))


if __name__ == "__main__":
    main()

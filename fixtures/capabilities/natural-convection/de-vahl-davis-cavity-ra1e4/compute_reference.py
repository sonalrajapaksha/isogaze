import json
from pathlib import Path


def main():
    nu_bp = 0.18 * ((0.71 / 0.91) * 10000.0) ** 0.29
    assert abs(nu_bp - 2.243) / 2.243 < 0.10
    refs = json.loads((Path(__file__).parent / "reference.json").read_text(encoding="utf-8"))
    assert abs(refs[0]["value"] - 2.243) < 1e-9
    print("OK", 2.243)


if __name__ == "__main__":
    main()

import json
from pathlib import Path


def main():
    nu_bp = 0.18 * ((7.0 / 7.2) * 10000.0) ** 0.29
    refs = json.loads((Path(__file__).parent / "reference.json").read_text(encoding="utf-8"))
    assert abs(refs[0]["value"] - nu_bp) / nu_bp < 1e-5
    print("OK", round(nu_bp, 4))


if __name__ == "__main__":
    main()

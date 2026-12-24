import json
from pathlib import Path


def main():
    ra = 9.81 * 3.33e-3 * 10.0 * (0.01 ** 3) / (1.56e-5 * 2.20e-5)
    assert ra < 1500.0
    refs = json.loads((Path(__file__).parent / "reference.json").read_text(encoding="utf-8"))
    assert abs(refs[0]["value"] - 1.0) < 1e-9
    print("OK", 1.0, "Ra=", round(ra, 1))


if __name__ == "__main__":
    main()

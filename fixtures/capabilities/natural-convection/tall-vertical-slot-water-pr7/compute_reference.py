import json
from pathlib import Path


def main():
    w = 0.25 * 0.0254
    ra = 9.81 * 2.07e-4 * 2.0 * (w ** 3) / (1.004e-6 * 1.43e-7)
    assert ra < 10000.0
    refs = json.loads((Path(__file__).parent / "reference.json").read_text(encoding="utf-8"))
    assert abs(refs[0]["value"] - 1.0) < 1e-9
    print("OK", 1.0, "Ra=", round(ra, 1))


if __name__ == "__main__":
    main()

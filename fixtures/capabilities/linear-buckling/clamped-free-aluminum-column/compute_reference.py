import json
import math
from pathlib import Path


def main():
    e_mod, length, side, p0 = 68.9e9, 1.2, 0.024, 1000.0
    inertia = (side ** 4) / 12.0
    lam = ((math.pi ** 2) * e_mod * inertia / (4.0 * length ** 2)) / p0
    refs = json.loads((Path(__file__).parent / "reference.json").read_text(encoding="utf-8"))
    assert abs(refs[0]["value"] - lam) / lam < 1e-5
    print("OK", round(lam, 5))


if __name__ == "__main__":
    main()

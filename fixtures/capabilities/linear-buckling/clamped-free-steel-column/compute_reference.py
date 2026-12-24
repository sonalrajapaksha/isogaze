import json
import math
from pathlib import Path


def main():
    e_mod, length, width, height, p0 = 210e9, 1.5, 0.03, 0.015, 1000.0
    inertia = width * (height ** 3) / 12.0
    lam1 = ((math.pi ** 2) * e_mod * inertia / (4.0 * length ** 2)) / p0
    lam2 = 9.0 * lam1
    assert abs(lam2 / lam1 - 9.0) < 1e-12
    refs = json.loads((Path(__file__).parent / "reference.json").read_text(encoding="utf-8"))
    assert abs(refs[0]["value"] - lam1) / lam1 < 1e-5
    assert abs(refs[1]["value"] - lam2) / lam2 < 1e-5
    print("OK", round(lam1, 5), round(lam2, 5))


if __name__ == "__main__":
    main()

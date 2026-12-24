import json
import math
from pathlib import Path


def main():
    e_mod, length, width, height, p0 = 113.8e9, 0.9, 0.02, 0.01, 1000.0
    inertia = width * (height ** 3) / 12.0
    a, b = 4.3, 4.6
    fa = math.tan(a) - a
    for _ in range(100):
        m = 0.5 * (a + b)
        if fa * (math.tan(m) - m) <= 0.0:
            b = m
        else:
            a, fa = m, math.tan(m) - m
    kl = 0.5 * (a + b)
    lam = ((kl ** 2) * e_mod * inertia / (length ** 2)) / p0
    refs = json.loads((Path(__file__).parent / "reference.json").read_text(encoding="utf-8"))
    assert abs(refs[0]["value"] - lam) / lam < 1e-5
    print("OK", round(lam, 5))


if __name__ == "__main__":
    main()

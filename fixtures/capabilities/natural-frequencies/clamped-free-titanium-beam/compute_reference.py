import json
import math
from pathlib import Path


def solve_root(a, b):
    fa = math.cos(a) * math.cosh(a) + 1.0
    for _ in range(100):
        m = 0.5 * (a + b)
        fm = math.cos(m) * math.cosh(m) + 1.0
        if fa * fm <= 0.0:
            b = m
        else:
            a = m
            fa = fm
    return 0.5 * (a + b)


def main():
    young_modulus = 113.8e9
    density = 4430.0
    length = 0.5
    width = 0.015
    height = 0.008
    area = width * height
    inertia = width * (height ** 3) / 12.0

    lam1 = solve_root(1.5, 2.2)
    lam2 = solve_root(4.4, 5.0)
    coeff = math.sqrt(young_modulus * inertia / (density * area)) / (2.0 * math.pi * length ** 2)
    exact = [(lam1 ** 2) * coeff, (lam2 ** 2) * coeff]

    rayleigh_lam1_sq = (math.pi ** 2 / 4.0) / math.sqrt(3.0 - 8.0 / math.pi)
    rayleigh_f1 = rayleigh_lam1_sq * coeff
    assert exact[0] < rayleigh_f1 < exact[0] * 1.05

    ref_path = Path(__file__).parent / "reference.json"
    refs = json.loads(ref_path.read_text(encoding="utf-8"))
    for entry, val in zip(refs, exact):
        assert abs(entry["value"] - val) / val < 1e-6
    print("OK", [round(v, 4) for v in exact])


if __name__ == "__main__":
    main()

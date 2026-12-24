import json
import math
from pathlib import Path


def simpson(func, a, b, n):
    h = (b - a) / n
    total = func(a) + func(b)
    for i in range(1, n):
        total += (4.0 if i % 2 == 1 else 2.0) * func(a + i * h)
    return total * h / 3.0


def main():
    e_mod, rho, length, width, height, zeta, a_base = 113.8e9, 4430.0, 0.4, 0.015, 0.008, 0.03, 10.0
    area = width * height
    inertia = width * (height ** 3) / 12.0
    lo, hi = 1.5, 2.2
    for _ in range(100):
        m = 0.5 * (lo + hi)
        if (math.cos(lo) * math.cosh(lo) + 1.0) * (math.cos(m) * math.cosh(m) + 1.0) <= 0.0:
            hi = m
        else:
            lo = m
    lam1 = 0.5 * (lo + hi)
    sig1 = (math.sinh(lam1) - math.sin(lam1)) / (math.cosh(lam1) + math.cos(lam1))

    def phi(s):
        return math.cosh(lam1 * s) - math.cos(lam1 * s) - sig1 * (math.sinh(lam1 * s) - math.sin(lam1 * s))

    p_tip = phi(1.0)
    gamma1 = simpson(lambda s: phi(s) / p_tip, 0.0, 1.0, 400) / simpson(lambda s: (phi(s) / p_tip) ** 2, 0.0, 1.0, 400)
    assert abs(gamma1 - 1.56598) < 1e-4

    w1 = (lam1 ** 2 / (length ** 2)) * math.sqrt(e_mod * inertia / (rho * area))
    w_rel = gamma1 * a_base / (2.0 * zeta * (w1 ** 2))

    refs = json.loads((Path(__file__).parent / "reference.json").read_text(encoding="utf-8"))
    assert abs(refs[0]["value"] - w_rel) / w_rel < 1e-5
    print("OK", round(w_rel, 7))


if __name__ == "__main__":
    main()

import json
import math
from pathlib import Path


def simpson(func, a, b, n):
    h = (b - a) / n
    total = func(a) + func(b)
    for i in range(1, n):
        total += (4.0 if i % 2 == 1 else 2.0) * func(a + i * h)
    return total * h / 3.0


def solve_tan_root(a, b):
    fa = math.tan(a) - a
    for _ in range(100):
        m = 0.5 * (a + b)
        fm = math.tan(m) - m
        if fa * fm <= 0.0:
            b = m
        else:
            a = m
            fa = fm
    return 0.5 * (a + b)


def main():
    e_mod, length, width, height = 113.8e9, 0.9, 0.02, 0.01
    inertia = width * (height ** 3) / 12.0
    kl = solve_tan_root(4.3, 4.6)
    k = kl / length
    exact = (kl ** 2) * e_mod * inertia / (length ** 2)

    num = e_mod * inertia * simpson(lambda x: ((k ** 2) * (math.cos(k * x) - math.sin(k * x) / kl)) ** 2, 0.0, length, 400)
    den = simpson(lambda x: (k * (math.sin(k * x) + (math.cos(k * x) - 1.0) / kl)) ** 2, 0.0, length, 400)
    assert abs(num / den - exact) / exact < 1e-9

    refs = json.loads((Path(__file__).parent / "reference.json").read_text(encoding="utf-8"))
    assert abs(refs[0]["value"] - exact) / exact < 1e-5
    print("OK", round(exact, 4))


if __name__ == "__main__":
    main()

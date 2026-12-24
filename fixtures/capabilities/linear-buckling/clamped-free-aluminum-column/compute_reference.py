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
    e_mpa, length_mm, diam_mm = 68900.0, 1200.0, 24.0
    inertia = math.pi * (diam_mm ** 4) / 64.0
    exact = (math.pi ** 2) * e_mpa * inertia / (4.0 * length_mm ** 2)

    k = math.pi / (2.0 * length_mm)
    num = e_mpa * inertia * simpson(lambda x: ((k ** 2) * math.cos(k * x)) ** 2, 0.0, length_mm, 400)
    den = simpson(lambda x: (k * math.sin(k * x)) ** 2, 0.0, length_mm, 400)
    assert abs(num / den - exact) / exact < 1e-9

    parabolic_upper = 3.0 * e_mpa * inertia / (length_mm ** 2)
    assert exact < parabolic_upper < exact * 1.25

    refs = json.loads((Path(__file__).parent / "reference.json").read_text(encoding="utf-8"))
    assert abs(refs[0]["value"] - exact) / exact < 1e-5
    print("OK", round(exact, 4))


if __name__ == "__main__":
    main()

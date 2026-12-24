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
    e_mod = 117e9
    length = 40.0 * 0.0254
    do = 1.0 * 0.0254
    di = 0.8 * 0.0254
    inertia = math.pi * (do ** 4 - di ** 4) / 64.0
    exact = 4.0 * (math.pi ** 2) * e_mod * inertia / (length ** 2)

    k = 2.0 * math.pi / length
    num = e_mod * inertia * simpson(lambda x: ((k ** 2) * math.cos(k * x)) ** 2, 0.0, length, 400)
    den = simpson(lambda x: (k * math.sin(k * x)) ** 2, 0.0, length, 400)
    assert abs(num / den - exact) / exact < 1e-9

    refs = json.loads((Path(__file__).parent / "reference.json").read_text(encoding="utf-8"))
    assert abs(refs[0]["value"] - exact) / exact < 1e-5
    print("OK", round(exact, 4))


if __name__ == "__main__":
    main()

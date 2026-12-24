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
    e_mod, length, width, height = 210e9, 1.5, 0.03, 0.015
    inertia = width * (height ** 3) / 12.0
    exact = [(n ** 2) * (math.pi ** 2) * e_mod * inertia / (length ** 2) for n in (1, 2)]

    for idx, n in enumerate((1, 2)):
        k = n * math.pi / length
        num = e_mod * inertia * simpson(lambda x: (k ** 2 * math.sin(k * x)) ** 2, 0.0, length, 400)
        den = simpson(lambda x: (k * math.cos(k * x)) ** 2, 0.0, length, 400)
        assert abs(num / den - exact[idx]) / exact[idx] < 1e-10
    assert abs(exact[1] / exact[0] - 4.0) < 1e-12

    refs = json.loads((Path(__file__).parent / "reference.json").read_text(encoding="utf-8"))
    for entry, val in zip(refs, exact):
        assert abs(entry["value"] - val) / val < 1e-5
    print("OK", [round(v, 4) for v in exact])


if __name__ == "__main__":
    main()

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
    e_mod, area, length, q_load = 200e9, 1e-4, 2.0, 500.0
    delta = (3.0 * q_load * (length ** 4) / (64.0 * e_mod * area)) ** (1.0 / 3.0)
    tension = q_load * (length ** 2) / (8.0 * delta)

    arc = simpson(lambda x: math.sqrt(1.0 + ((4.0 * delta / (length ** 2)) * (length - 2.0 * x)) ** 2), 0.0, length, 400)
    t_exact_arc = e_mod * area * (arc - length) / length
    assert abs(t_exact_arc - tension) / tension < 5e-4

    refs = json.loads((Path(__file__).parent / "reference.json").read_text(encoding="utf-8"))
    assert abs(refs[0]["value"] - delta) / delta < 1e-5
    assert abs(refs[1]["value"] - tension) / tension < 1e-5
    print("OK", round(delta, 6), round(tension, 4))


if __name__ == "__main__":
    main()

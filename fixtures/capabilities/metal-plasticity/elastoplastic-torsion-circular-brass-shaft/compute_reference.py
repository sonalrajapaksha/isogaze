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
    radius, sy = 0.025, 200e6
    tau_y = sy / math.sqrt(3.0)
    tp = (2.0 * math.pi / 3.0) * tau_y * (radius ** 3)
    re = 0.5 * radius
    t_part = tp * (1.0 - 0.25 * ((re / radius) ** 3))

    t_el = simpson(lambda r: 2.0 * math.pi * (r ** 2) * tau_y * (r / re), 0.0, re, 100)
    t_pl = simpson(lambda r: 2.0 * math.pi * (r ** 2) * tau_y, re, radius, 100)
    assert abs((t_el + t_pl) - t_part) / t_part < 1e-12

    refs = json.loads((Path(__file__).parent / "reference.json").read_text(encoding="utf-8"))
    assert abs(refs[0]["value"] - t_part) / t_part < 1e-5
    assert abs(refs[1]["value"] - tp) / tp < 1e-5
    print("OK", round(t_part, 4), round(tp, 4))


if __name__ == "__main__":
    main()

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
    g, w, dt, nu, beta = 9.81, 0.01, 10.0, 1.56e-5, 3.33e-3
    vmax = g * beta * dt * (w ** 2) / (72.0 * math.sqrt(3.0) * nu)

    def vel(x):
        s = x / w
        return (g * beta * dt * (w ** 2) / (12.0 * nu)) * s * (1.0 - s) * (1.0 - 2.0 * s)

    assert abs(simpson(vel, 0.0, w, 200)) < 1e-12
    x_peak = w * (0.5 - 1.0 / (2.0 * math.sqrt(3.0)))
    assert abs(vel(x_peak) - vmax) / vmax < 1e-12

    refs = json.loads((Path(__file__).parent / "reference.json").read_text(encoding="utf-8"))
    assert abs(refs[0]["value"] - vmax) / vmax < 1e-5
    assert abs(refs[1]["value"] - 1.0) < 1e-9
    print("OK", round(vmax, 6), 1.0)


if __name__ == "__main__":
    main()

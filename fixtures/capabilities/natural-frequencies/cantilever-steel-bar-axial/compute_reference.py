import json
import math
from pathlib import Path


def simpson_integral(func, a, b, n):
    h = (b - a) / n
    total = func(a) + func(b)
    for i in range(1, n):
        weight = 4.0 if i % 2 == 1 else 2.0
        total += weight * func(a + i * h)
    return total * h / 3.0


def main():
    young_modulus = 210e9
    density = 7850.0
    length = 1.2
    wave_speed = math.sqrt(young_modulus / density)
    exact = [(2 * n - 1) * wave_speed / (4.0 * length) for n in (1, 2, 3)]

    for idx, n in enumerate((1, 2, 3)):
        k = (2 * n - 1) * math.pi / (2.0 * length)
        stiffness = young_modulus * simpson_integral(lambda x: (k * math.cos(k * x)) ** 2, 0.0, length, 400)
        mass = density * simpson_integral(lambda x: math.sin(k * x) ** 2, 0.0, length, 400)
        rayleigh_f = math.sqrt(stiffness / mass) / (2.0 * math.pi)
        assert abs(rayleigh_f - exact[idx]) / exact[idx] < 1e-10

    assert abs(exact[1] / exact[0] - 3.0) < 1e-12
    assert abs(exact[2] / exact[0] - 5.0) < 1e-12

    ref_path = Path(__file__).parent / "reference.json"
    refs = json.loads(ref_path.read_text(encoding="utf-8"))
    for entry, val in zip(refs, exact):
        assert abs(entry["value"] - val) / val < 1e-6
    print("OK", [round(v, 4) for v in exact])


if __name__ == "__main__":
    main()

import json
import math
from pathlib import Path


def main():
    e_mpa, rho, length, width, height, zeta, f0 = 210000.0, 7.85e-9, 800.0, 20.0, 10.0, 0.02, 10.0
    area = width * height
    inertia = width * (height ** 3) / 12.0
    w1 = ((math.pi / length) ** 2) * math.sqrt(e_mpa * inertia / (rho * area))

    def mid_amp(omega):
        total = 0j
        for n in range(1, 80, 2):
            wn = ((n * math.pi / length) ** 2) * math.sqrt(e_mpa * inertia / (rho * area))
            total += (2.0 * f0 / (rho * area * length)) / (wn ** 2 - omega ** 2 + 2j * zeta * wn * omega)
        return abs(total)

    w_static = f0 * (length ** 3) / (48.0 * e_mpa * inertia)
    assert abs(mid_amp(0.0) - w_static) / w_static < 1e-4

    a08 = mid_amp(0.8 * w1)
    a10 = mid_amp(w1)
    a10_single = (2.0 * f0 / (rho * area * length)) / (2.0 * zeta * (w1 ** 2))
    assert abs(a10 - a10_single) / a10 < 1e-3

    refs = json.loads((Path(__file__).parent / "reference.json").read_text(encoding="utf-8"))
    assert abs(refs[0]["value"] - a08) / a08 < 1e-5
    assert abs(refs[1]["value"] - a10) / a10 < 1e-5
    print("OK", round(a08, 6), round(a10, 6))


if __name__ == "__main__":
    main()

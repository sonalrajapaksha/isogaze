import json
import math
from pathlib import Path


def main():
    e_mod, rho, length, area, zeta, f0, freq = 68900000000.0, 2700.0, 1.0, 0.0004, 0.02, 1000.0, 800.0
    c0 = math.sqrt(e_mod / rho)
    om = 2.0 * math.pi * freq
    u_sum = 0j
    for n in range(1, 200):
        wn = (2 * n - 1) * math.pi * c0 / (2.0 * length)
        u_sum += (2.0 * f0 / (rho * area * length)) / (wn ** 2 - om ** 2 + 2j * zeta * wn * om)
    amp = abs(u_sum)
    u_static = f0 * length / (e_mod * area)
    assert amp > 0.1 * u_static
    refs = json.loads((Path(__file__).parent / "reference.json").read_text(encoding="utf-8"))
    assert abs(refs[0]["value"] - amp) / amp < 1e-5
    print("OK", round(amp, 9))


if __name__ == "__main__":
    main()

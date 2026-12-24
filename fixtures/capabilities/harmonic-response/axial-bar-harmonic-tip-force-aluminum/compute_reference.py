import cmath
import json
import math
from pathlib import Path


def main():
    length, area, e_mod, rho, eta, f0, freq = 1.0, 4e-4, 68.9e9, 2700.0, 0.04, 1000.0, 800.0
    omega = 2.0 * math.pi * freq
    e_star = e_mod * complex(1.0, eta)
    k_star = omega * cmath.sqrt(rho / e_star)
    u_exact = f0 * cmath.tan(k_star * length) / (e_star * area * k_star)
    amp = abs(u_exact)
    phase_lag = -cmath.phase(u_exact)

    c0 = math.sqrt(e_mod / rho)
    u_modal = 0j
    for n in range(1, 501):
        wn = (2 * n - 1) * math.pi * c0 / (2.0 * length)
        u_modal += (2.0 * f0 / (rho * area * length)) / ((wn ** 2) * complex(1.0, eta) - omega ** 2)
    assert abs(abs(u_modal) - amp) / amp < 5e-4

    refs = json.loads((Path(__file__).parent / "reference.json").read_text(encoding="utf-8"))
    assert abs(refs[0]["value"] - amp) / amp < 1e-5
    assert abs(refs[1]["value"] - phase_lag) / phase_lag < 1e-5
    print("OK", round(amp, 8), round(phase_lag, 6))


if __name__ == "__main__":
    main()

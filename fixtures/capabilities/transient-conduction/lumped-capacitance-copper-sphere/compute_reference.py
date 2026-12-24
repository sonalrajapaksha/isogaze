import json
import math
from pathlib import Path


def main():
    r, rho, cp, k_cu, h, ti, tinf = 0.01, 8960.0, 385.0, 385.0, 20.0, 500.0, 300.0
    tau = rho * cp * r / (3.0 * h)
    t300 = tinf + (ti - tinf) * math.exp(-300.0 / tau)
    t900 = tinf + (ti - tinf) * math.exp(-900.0 / tau)

    bi_r = h * r / k_cu
    lo, hi = 1e-6, 1.0
    for _ in range(100):
        m = 0.5 * (lo + hi)
        if (1.0 - m / math.tan(m) - bi_r) < 0.0:
            lo = m
        else:
            hi = m
    z1 = 0.5 * (lo + hi)
    c1 = 4.0 * (math.sin(z1) - z1 * math.cos(z1)) / (2.0 * z1 - math.sin(2.0 * z1))
    alpha = k_cu / (rho * cp)
    t300_exact = tinf + (ti - tinf) * c1 * math.exp(-(z1 ** 2) * alpha * 300.0 / (r ** 2))
    assert abs(t300_exact - t300) / t300 < 2e-4

    refs = json.loads((Path(__file__).parent / "reference.json").read_text(encoding="utf-8"))
    assert abs(refs[0]["value"] - t300) / t300 < 1e-5
    assert abs(refs[1]["value"] - t900) / t900 < 1e-5
    print("OK", round(t300, 4), round(t900, 4))


if __name__ == "__main__":
    main()

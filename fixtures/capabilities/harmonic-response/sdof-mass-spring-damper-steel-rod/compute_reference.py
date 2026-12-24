import json
import math
from pathlib import Path


def main():
    k_val, m_val, zeta, f0 = 1.0e5, 2.5, 0.05, 100.0
    wn = math.sqrt(k_val / m_val)
    c_val = 2.0 * zeta * math.sqrt(k_val * m_val)
    amp_05 = (f0 / k_val) / math.sqrt((1.0 - 0.25) ** 2 + (2.0 * zeta * 0.5) ** 2)
    amp_10 = (f0 / k_val) / (2.0 * zeta)

    omega = wn
    period = 2.0 * math.pi / omega
    dt = period / 100.0
    x, v = 0.0, 0.0
    peak = 0.0
    for step in range(8000):
        t = step * dt
        def rhs(tt, xx, vv):
            return vv, (f0 * math.cos(omega * tt) - c_val * vv - k_val * xx) / m_val
        k1x, k1v = rhs(t, x, v)
        k2x, k2v = rhs(t + 0.5 * dt, x + 0.5 * dt * k1x, v + 0.5 * dt * k1v)
        k3x, k3v = rhs(t + 0.5 * dt, x + 0.5 * dt * k2x, v + 0.5 * dt * k2v)
        k4x, k4v = rhs(t + dt, x + dt * k3x, v + dt * k3v)
        x += (dt / 6.0) * (k1x + 2.0 * k2x + 2.0 * k3x + k4x)
        v += (dt / 6.0) * (k1v + 2.0 * k2v + 2.0 * k3v + k4v)
        if step >= 7500:
            peak = max(peak, abs(x))
    assert abs(peak - amp_10) / amp_10 < 2e-3

    refs = json.loads((Path(__file__).parent / "reference.json").read_text(encoding="utf-8"))
    assert abs(refs[0]["value"] - amp_05) / amp_05 < 1e-5
    assert abs(refs[1]["value"] - amp_10) / amp_10 < 1e-5
    print("OK", round(amp_05, 6), round(amp_10, 6))


if __name__ == "__main__":
    main()

import json
from pathlib import Path


def main():
    h, length, w, mu, u_top, dp = 0.01, 1.6, 0.08, 0.04, 0.0625, 40.0
    u_mean = 0.5 * u_top + (h ** 2) * dp / (12.0 * mu * length)
    q_rate = u_mean * h * w
    n = 1000
    def velocity(s):
        return u_top * s + h**2 * dp / (2 * mu * length) * s * (1 - s)
    integrated_flow = h * w * sum(velocity((i + .5) / n) for i in range(n)) / n
    assert abs(integrated_flow / q_rate - 1) < 1e-6
    refs = json.loads((Path(__file__).parent / "reference.json").read_text(encoding="utf-8"))
    assert abs(refs[0]["value"] - dp) / dp < 1e-6
    assert abs(refs[1]["value"] - q_rate) / q_rate < 1e-6
    print("OK", dp, round(q_rate, 9))


if __name__ == "__main__":
    main()

import json
import math
from pathlib import Path


def main():
    rho, mu = 820.0, 0.002
    d1, d2, length = 0.5 * 0.0254, 0.75 * 0.0254, 40.0 * 0.0254
    q_tot = 2.0e-5
    q1 = q_tot * (d1 ** 4) / (d1 ** 4 + d2 ** 4)
    q2 = q_tot * (d2 ** 4) / (d1 ** 4 + d2 ** 4)
    dp1 = 128.0 * mu * length * q1 / (math.pi * d1 ** 4)
    dp2 = 128.0 * mu * length * q2 / (math.pi * d2 ** 4)
    assert abs(dp1 - dp2) / dp1 < 1e-12
    assert abs((q1 + q2) - q_tot) / q_tot < 1e-12
    re1 = 4.0 * rho * q1 / (math.pi * mu * d1)
    re2 = 4.0 * rho * q2 / (math.pi * mu * d2)
    assert re1 < 600.0 and re2 < 600.0

    refs = json.loads((Path(__file__).parent / "reference.json").read_text(encoding="utf-8"))
    assert abs(refs[0]["value"] - q1) / q1 < 1e-4
    assert abs(refs[1]["value"] - q2) / q2 < 1e-4
    assert abs(refs[2]["value"] - dp1) / dp1 < 1e-4
    print("OK", round(q1, 8), round(q2, 8), round(dp1, 4))


if __name__ == "__main__":
    main()

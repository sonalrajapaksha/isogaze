import json
import math
from pathlib import Path


def main():
    rho, mu, radius, length, umean = 998.0, 1.002e-3, 0.012, 0.6, 0.02
    dp = 8.0 * mu * length * umean / (radius ** 2)
    q_rate = math.pi * (radius ** 2) * umean
    re = rho * umean * (2.0 * radius) / mu
    assert re < 1000.0
    refs = json.loads((Path(__file__).parent / "reference.json").read_text(encoding="utf-8"))
    assert abs(refs[0]["value"] - dp) / dp < 1e-6
    assert abs(refs[1]["value"] - q_rate) / q_rate < 1e-6
    print("OK", round(dp, 4), round(q_rate, 8))


if __name__ == "__main__":
    main()

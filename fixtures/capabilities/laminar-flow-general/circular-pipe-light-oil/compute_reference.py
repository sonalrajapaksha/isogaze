import json
import math
from pathlib import Path


def main():
    rho, mu, radius, length, umean = 820.0, 0.002, 0.25 * 0.0254, 40.0 * 0.0254, 0.05
    dp = 8.0 * mu * length * umean / (radius ** 2)
    q_rate = math.pi * (radius ** 2) * umean
    assert rho * umean * (2.0 * radius) / mu < 500.0
    refs = json.loads((Path(__file__).parent / "reference.json").read_text(encoding="utf-8"))
    assert abs(refs[0]["value"] - dp) / dp < 1e-6
    assert abs(refs[1]["value"] - q_rate) / q_rate < 1e-6
    print("OK", round(dp, 4), round(q_rate, 8))


if __name__ == "__main__":
    main()

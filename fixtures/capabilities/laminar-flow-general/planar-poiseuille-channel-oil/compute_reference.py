import json
from pathlib import Path


def main():
    rho, mu, h, w, length, umean = 870.0, 0.04, 0.01, 0.01, 0.2, 0.25
    dp = 12.0 * mu * length * umean / (h ** 2)
    q_rate = umean * h * w
    re = rho * umean * (2.0 * h) / mu
    assert re < 200.0
    refs = json.loads((Path(__file__).parent / "reference.json").read_text(encoding="utf-8"))
    assert abs(refs[0]["value"] - dp) / dp < 1e-6
    assert abs(refs[1]["value"] - q_rate) / q_rate < 1e-6
    print("OK", round(dp, 4), round(q_rate, 8))


if __name__ == "__main__":
    main()

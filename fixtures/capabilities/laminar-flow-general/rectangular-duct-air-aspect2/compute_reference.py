import json
import math
from pathlib import Path


def duct_flow(w, h, mu, neg_dpdx):
    series = sum(math.tanh(n * math.pi * w / (2.0 * h)) / (n ** 5) for n in range(1, 200, 2))
    return (w * (h ** 3) / (12.0 * mu)) * neg_dpdx * (1.0 - (192.0 / (math.pi ** 5)) * (h / w) * series)


def main():
    mu, w, h, neg_dpdx = 1.81e-5, 0.04, 0.02, 0.5
    q1 = duct_flow(w, h, mu, neg_dpdx)
    q2 = duct_flow(h, w, mu, neg_dpdx)
    assert abs(q1 - q2) / q1 < 1e-8
    refs = json.loads((Path(__file__).parent / "reference.json").read_text(encoding="utf-8"))
    assert abs(refs[0]["value"] - 0.5) < 1e-6
    assert abs(refs[1]["value"] - q1) / q1 < 1e-4
    print("OK", 0.5, round(q1, 7))


if __name__ == "__main__":
    main()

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

    dh = 2.0 * w * h / (w + h)
    f_re = 2.0 * neg_dpdx * (dh ** 2) / (mu * (q1 / (w * h)))
    assert abs(f_re - 62.192) < 0.01

    refs = json.loads((Path(__file__).parent / "reference.json").read_text(encoding="utf-8"))
    assert abs(refs[0]["value"] - q1) / q1 < 1e-4
    assert abs(refs[1]["value"] - f_re) / f_re < 1e-4
    print("OK", round(q1, 7), round(f_re, 4))


if __name__ == "__main__":
    main()

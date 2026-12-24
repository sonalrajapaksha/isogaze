import json
import math
from pathlib import Path


def simpson(func, a, b, n):
    h = (b - a) / n
    total = func(a) + func(b)
    for i in range(1, n):
        total += (4.0 if i % 2 == 1 else 2.0) * func(a + i * h)
    return total * h / 3.0


def main():
    rho, mu = 998.0, 1.002e-3
    ri, ro, length, dp = 0.010, 0.025, 0.5, 1.0
    neg_dpdx = dp / length
    coeff = (ro ** 2 - ri ** 2) / math.log(ro / ri)
    q_rate = (math.pi * neg_dpdx / (8.0 * mu)) * (ro ** 4 - ri ** 4 - (ro ** 2 - ri ** 2) * coeff)
    r_max = math.sqrt(coeff / 2.0)

    def vel(r):
        return (neg_dpdx / (4.0 * mu)) * (ro ** 2 - r ** 2 + coeff * math.log(r / ro))

    u_max = vel(r_max)
    q_num = simpson(lambda r: 2.0 * math.pi * r * vel(r), ri, ro, 400)
    assert abs(q_num - q_rate) / q_rate < 1e-9

    area = math.pi * (ro ** 2 - ri ** 2)
    dh = 2.0 * (ro - ri)
    re_dh = rho * (q_rate / area) * dh / mu
    assert re_dh < 2000.0

    refs = json.loads((Path(__file__).parent / "reference.json").read_text(encoding="utf-8"))
    assert abs(refs[0]["value"] - q_rate) / q_rate < 1e-4
    assert abs(refs[1]["value"] - u_max) / u_max < 1e-4
    print("OK", round(q_rate, 7), round(u_max, 5), "Re=", round(re_dh, 1))


if __name__ == "__main__":
    main()

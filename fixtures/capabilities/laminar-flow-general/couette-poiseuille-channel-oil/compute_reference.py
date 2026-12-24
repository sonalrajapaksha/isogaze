import json
from pathlib import Path


def simpson(func, a, b, n):
    h = (b - a) / n
    total = func(a) + func(b)
    for i in range(1, n):
        total += (4.0 if i % 2 == 1 else 2.0) * func(a + i * h)
    return total * h / 3.0


def main():
    mu, height, uw, neg_dpdx = 0.04, 0.01, 0.5, 200.0
    q_rate = 0.5 * uw * height + (height ** 3 / (12.0 * mu)) * neg_dpdx
    tau_bot = mu * uw / height + 0.5 * height * neg_dpdx
    tau_top = mu * uw / height - 0.5 * height * neg_dpdx

    def vel(y):
        s = y / height
        return uw * s + (height ** 2 / (2.0 * mu)) * neg_dpdx * s * (1.0 - s)

    q_num = simpson(vel, 0.0, height, 200)
    assert abs(q_num - q_rate) / q_rate < 1e-10
    assert abs((tau_bot - tau_top) - height * neg_dpdx) < 1e-12

    refs = json.loads((Path(__file__).parent / "reference.json").read_text(encoding="utf-8"))
    assert abs(refs[0]["value"] - q_rate) / q_rate < 1e-4
    assert abs(refs[1]["value"] - tau_bot) / tau_bot < 1e-4
    print("OK", round(q_rate, 6), round(tau_bot, 4))


if __name__ == "__main__":
    main()

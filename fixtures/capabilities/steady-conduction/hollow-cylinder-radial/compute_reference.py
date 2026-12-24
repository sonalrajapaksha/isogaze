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
    k_cu, ri, ro, length, ti, to, rm = 385.0, 0.02, 0.05, 0.2, 373.15, 293.15, 0.035
    q_sec = 0.5 * math.pi * k_cu * length * (ti - to) / math.log(ro / ri)
    t_mid = ti + (to - ti) * math.log(rm / ri) / math.log(ro / ri)
    dt_mid = simpson(lambda r: -(4.0 * q_sec) / (2.0 * math.pi * k_cu * length * r), ri, rm, 400)
    assert abs((ti + dt_mid) - t_mid) < 1e-8
    refs = json.loads((Path(__file__).parent / "reference.json").read_text(encoding="utf-8"))
    assert abs(refs[0]["value"] - q_sec) / q_sec < 1e-6
    assert abs(refs[1]["value"] - t_mid) / t_mid < 1e-6
    print("OK", round(q_sec, 4), round(t_mid, 4))


if __name__ == "__main__":
    main()

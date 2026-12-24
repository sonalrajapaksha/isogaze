import json
import math
from pathlib import Path


def main():
    e_mod, length, width, height = 200e9, 1.0, 0.02, 0.004
    inertia = width * (height ** 3) / 12.0
    moment = 0.5 * math.pi * e_mod * inertia / length
    ux_exact = 2.0 * length / math.pi - length
    uy_exact = 2.0 * length / math.pi
    th_exact = 0.5 * math.pi

    n = 400
    ds = length / n
    kappa = moment / (e_mod * inertia)
    x, y, th = 0.0, 0.0, 0.0
    for _ in range(n):
        th_mid = th + 0.5 * kappa * ds
        th_next = th + kappa * ds
        x += (ds / 6.0) * (math.cos(th) + 4.0 * math.cos(th_mid) + math.cos(th_next))
        y += (ds / 6.0) * (math.sin(th) + 4.0 * math.sin(th_mid) + math.sin(th_next))
        th = th_next
    assert abs((x - length) - ux_exact) < 1e-10
    assert abs(y - uy_exact) < 1e-10
    assert abs(th - th_exact) < 1e-10

    refs = json.loads((Path(__file__).parent / "reference.json").read_text(encoding="utf-8"))
    assert abs(refs[0]["value"] - ux_exact) / abs(ux_exact) < 1e-5
    assert abs(refs[1]["value"] - uy_exact) / uy_exact < 1e-5
    assert abs(refs[2]["value"] - th_exact) / th_exact < 1e-5
    print("OK", round(ux_exact, 5), round(uy_exact, 5), round(th_exact, 5))


if __name__ == "__main__":
    main()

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
    e_mod, nu, alpha, ri, ro, dt = 113.8e9, 0.342, 8.6e-6, 0.02, 0.05, 100.0
    ln_r = math.log(ro / ri)
    pref = alpha * e_mod * dt / (2.0 * (1.0 - nu))

    def sig_theta(r):
        return (pref / ln_r) * (1.0 - math.log(ro / r) - (ri ** 2 / (ro ** 2 - ri ** 2)) * (1.0 + (ro / r) ** 2) * ln_r)

    si = sig_theta(ri)
    so = sig_theta(ro)
    si_closed = pref * (1.0 / ln_r - 2.0 * (ro ** 2) / (ro ** 2 - ri ** 2))
    so_closed = pref * (1.0 / ln_r - 2.0 * (ri ** 2) / (ro ** 2 - ri ** 2))
    assert abs(si - si_closed) / abs(si) < 1e-12
    assert abs(so - so_closed) / abs(so) < 1e-12

    net_hoop = simpson(sig_theta, ri, ro, 400)
    assert abs(net_hoop) / (abs(si) * (ro - ri)) < 1e-8

    refs = json.loads((Path(__file__).parent / "reference.json").read_text(encoding="utf-8"))
    assert abs(refs[0]["value"] - si) / abs(si) < 1e-4
    assert abs(refs[1]["value"] - so) / abs(so) < 1e-4
    print("OK", round(si, 2), round(so, 2))


if __name__ == "__main__":
    main()

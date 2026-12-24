import json
import math
from pathlib import Path


def simpson(func, a, b, n):
    h = (b - a) / n
    total = func(a) + func(b)
    for i in range(1, n):
        total += (4.0 if i % 2 == 1 else 2.0) * func(a + i * h)
    return total * h / 3.0


def integrate_elastica(alpha, k0):
    n = 400
    ds = 1.0 / n
    th, kp, x, y = 0.0, k0, 0.0, 0.0
    for _ in range(n):
        k1t, k1k = kp, -alpha * math.cos(th)
        k2t, k2k = kp + 0.5 * ds * k1k, -alpha * math.cos(th + 0.5 * ds * k1t)
        k3t, k3k = kp + 0.5 * ds * k2k, -alpha * math.cos(th + 0.5 * ds * k2t)
        k4t, k4k = kp + ds * k3k, -alpha * math.cos(th + ds * k3t)
        th_mid = th + 0.5 * ds * k1t
        th_next = th + (ds / 6.0) * (k1t + 2.0 * k2t + 2.0 * k3t + k4t)
        kp_next = kp + (ds / 6.0) * (k1k + 2.0 * k2k + 2.0 * k3k + k4k)
        x += (ds / 6.0) * (math.cos(th) + 2.0 * math.cos(th + 0.5 * ds * k1t) + 2.0 * math.cos(th + 0.5 * ds * k2t) + math.cos(th + ds * k3t))
        y += (ds / 6.0) * (math.sin(th) + 2.0 * math.sin(th + 0.5 * ds * k1t) + 2.0 * math.sin(th + 0.5 * ds * k2t) + math.sin(th + ds * k3t))
        th, kp = th_next, kp_next
    return kp, th, x, y


def main():
    alpha = 3.0
    length = 0.5
    lo, hi = 0.0, math.sqrt(2.0 * alpha)
    f_lo = integrate_elastica(alpha, lo)[0]
    for _ in range(80):
        mid = 0.5 * (lo + hi)
        f_mid = integrate_elastica(alpha, mid)[0]
        if f_lo * f_mid <= 0.0:
            hi = mid
        else:
            lo = mid
            f_lo = f_mid
    _, th_l, x_nd, y_nd = integrate_elastica(alpha, 0.5 * (lo + hi))

    x_closed = math.sqrt(2.0 * math.sin(th_l) / alpha)
    assert abs(x_nd - x_closed) < 1e-8

    k_sq = 0.5 * (1.0 + math.sin(th_l))
    phi0 = math.asin(1.0 / math.sqrt(2.0 * k_sq))
    ell_f = simpson(lambda p: 1.0 / math.sqrt(1.0 - k_sq * math.sin(p) ** 2), phi0, 0.5 * math.pi, 400)
    assert abs(ell_f - math.sqrt(alpha)) / math.sqrt(alpha) < 1e-8

    ux = (x_nd - 1.0) * length
    uy = y_nd * length
    refs = json.loads((Path(__file__).parent / "reference.json").read_text(encoding="utf-8"))
    assert abs(refs[0]["value"] - ux) / abs(ux) < 1e-5
    assert abs(refs[1]["value"] - uy) / uy < 1e-5
    assert abs(refs[2]["value"] - th_l) / th_l < 1e-5
    print("OK", round(ux, 5), round(uy, 5), round(th_l, 5))


if __name__ == "__main__":
    main()

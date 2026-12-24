import json
import math
from pathlib import Path


def integrate(alpha, gamma, k0, n):
    ds = 1.0 / n
    th, kp, x, y = 0.0, k0, 0.0, 0.0
    for _ in range(n):
        k1t, k1k = kp, -alpha * math.cos(th - gamma)
        k2t, k2k = kp + 0.5 * ds * k1k, -alpha * math.cos(th + 0.5 * ds * k1t - gamma)
        k3t, k3k = kp + 0.5 * ds * k2k, -alpha * math.cos(th + 0.5 * ds * k2t - gamma)
        k4t, k4k = kp + ds * k3k, -alpha * math.cos(th + ds * k3t - gamma)
        th_mid = th + 0.5 * ds * k1t
        th_next = th + (ds / 6.0) * (k1t + 2.0 * k2t + 2.0 * k3t + k4t)
        kp_next = kp + (ds / 6.0) * (k1k + 2.0 * k2k + 2.0 * k3k + k4k)
        x += (ds / 6.0) * (math.cos(th) + 2.0 * math.cos(th + 0.5 * ds * k1t) + 2.0 * math.cos(th + 0.5 * ds * k2t) + math.cos(th + ds * k3t))
        y += (ds / 6.0) * (math.sin(th) + 2.0 * math.sin(th + 0.5 * ds * k1t) + 2.0 * math.sin(th + 0.5 * ds * k2t) + math.sin(th + ds * k3t))
        th, kp = th_next, kp_next
    return kp, th, x, y


def solve(alpha, gamma, n):
    lo, hi = 0.0, math.sqrt(2.0 * alpha * (1.0 + abs(math.sin(gamma))))
    f_lo = integrate(alpha, gamma, lo, n)[0]
    for _ in range(80):
        mid = 0.5 * (lo + hi)
        f_mid = integrate(alpha, gamma, mid, n)[0]
        if f_lo * f_mid <= 0.0:
            hi = mid
        else:
            lo = mid
            f_lo = f_mid
    k0 = 0.5 * (lo + hi)
    _, th_l, x_nd, y_nd = integrate(alpha, gamma, k0, n)
    return k0, th_l, x_nd, y_nd


def main():
    alpha = 2.0
    gamma = math.pi / 4.0
    length = 20.0 * 0.0254
    k0, th_l, x_nd, y_nd = solve(alpha, gamma, 400)
    _, th_l2, x_nd2, y_nd2 = solve(alpha, gamma, 800)
    assert abs(x_nd - x_nd2) < 1e-10
    assert abs(y_nd - y_nd2) < 1e-10
    first_int = 0.5 * (k0 ** 2) - alpha * (math.sin(th_l - gamma) + math.sin(gamma))
    assert abs(first_int) < 1e-9

    ux = (x_nd - 1.0) * length
    uy = y_nd * length
    refs = json.loads((Path(__file__).parent / "reference.json").read_text(encoding="utf-8"))
    assert abs(refs[0]["value"] - ux) / abs(ux) < 1e-5
    assert abs(refs[1]["value"] - uy) / uy < 1e-5
    print("OK", round(ux, 5), round(uy, 5))


if __name__ == "__main__":
    main()

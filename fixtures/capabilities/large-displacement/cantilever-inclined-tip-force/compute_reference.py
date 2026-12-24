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
        th_next = th + (ds / 6.0) * (k1t + 2.0 * k2t + 2.0 * k3t + k4t)
        kp_next = kp + (ds / 6.0) * (k1k + 2.0 * k2k + 2.0 * k3k + k4k)
        x += (ds / 6.0) * (math.cos(th) + 2.0 * math.cos(th + 0.5 * ds * k1t) + 2.0 * math.cos(th + 0.5 * ds * k2t) + math.cos(th + ds * k3t))
        y += (ds / 6.0) * (math.sin(th) + 2.0 * math.sin(th + 0.5 * ds * k1t) + 2.0 * math.sin(th + 0.5 * ds * k2t) + math.sin(th + ds * k3t))
        th, kp = th_next, kp_next
    return kp, th, x, y


def main():
    alpha, gamma, length = 2.0, math.radians(45.0), 0.508
    lo, hi = 0.0, math.sqrt(2.0 * alpha * (1.0 + abs(math.sin(gamma))))
    flo = integrate(alpha, gamma, lo, 400)[0]
    for _ in range(80):
        mid = 0.5 * (lo + hi)
        if flo * integrate(alpha, gamma, mid, 400)[0] <= 0.0:
            hi = mid
        else:
            lo = mid
            flo = integrate(alpha, gamma, mid, 400)[0]
    k0 = 0.5 * (lo + hi)
    _, th_l, x_nd, y_nd = integrate(alpha, gamma, k0, 400)
    assert abs(0.5 * (k0 ** 2) - alpha * (math.sin(th_l - gamma) + math.sin(gamma))) < 1e-8
    ux, uz = (x_nd - 1.0) * length, y_nd * length
    refs = json.loads((Path(__file__).parent / "reference.json").read_text(encoding="utf-8"))
    assert abs(refs[0]["value"] - ux) / abs(ux) < 1e-5
    assert abs(refs[1]["value"] - uz) / uz < 1e-5
    print("OK", round(ux, 5), round(uz, 5))


if __name__ == "__main__":
    main()

import json
import math
from pathlib import Path


def thomas(a, b, c, d):
    n = len(d)
    bb = b[:]
    dd = d[:]
    for i in range(1, n):
        w = a[i] / bb[i - 1]
        bb[i] -= w * c[i - 1]
        dd[i] -= w * dd[i - 1]
    x = [0.0] * n
    x[-1] = dd[-1] / bb[-1]
    for i in range(n - 2, -1, -1):
        x[i] = (dd[i] - c[i] * x[i + 1]) / bb[i]
    return x


def main():
    half_l, k_val, rho, cp, ti, ts, t_end = 0.05, 50.0, 7850.0, 490.0, 400.0, 300.0, 100.0
    alpha = k_val / (rho * cp)
    fo = alpha * t_end / (half_l ** 2)
    theta = (4.0 / math.pi) * sum(((-1) ** n) / (2 * n + 1) * math.exp(-(((2 * n + 1) * math.pi / 2.0) ** 2) * fo) for n in range(40))
    t_center = ts + (ti - ts) * theta

    nx, nt = 60, 300
    dx = half_l / nx
    dt = t_end / nt
    r = alpha * dt / (2.0 * dx * dx)
    u = [1.0] * nx
    a = [-r] * nx
    b = [1.0 + 2.0 * r] * nx
    c = [-r] * nx
    a[0] = 0.0
    c[0] = -2.0 * r
    c[-1] = 0.0
    for _ in range(nt):
        rhs = [0.0] * nx
        rhs[0] = (1.0 - 2.0 * r) * u[0] + 2.0 * r * u[1]
        for i in range(1, nx - 1):
            rhs[i] = r * u[i - 1] + (1.0 - 2.0 * r) * u[i] + r * u[i + 1]
        rhs[-1] = r * u[-2] + (1.0 - 2.0 * r) * u[-1]
        u = thomas(a, b, c, rhs)
    t_cn = ts + (ti - ts) * u[0]
    assert abs(t_cn - t_center) / t_center < 2e-4

    refs = json.loads((Path(__file__).parent / "reference.json").read_text(encoding="utf-8"))
    assert abs(refs[0]["value"] - t_center) / t_center < 1e-5
    print("OK", round(t_center, 4))


if __name__ == "__main__":
    main()

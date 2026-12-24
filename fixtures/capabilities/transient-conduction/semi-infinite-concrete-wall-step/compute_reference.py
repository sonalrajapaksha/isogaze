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
    k_val, rho, cp, ti, ts, x_probe, t_end = 1.4, 2300.0, 880.0, 290.0, 390.0, 0.05, 1800.0
    alpha = k_val / (rho * cp)
    t_exact = ts + (ti - ts) * math.erf(x_probe / (2.0 * math.sqrt(alpha * t_end)))
    q_surf = k_val * (ts - ti) / math.sqrt(math.pi * alpha * t_end)

    nx, nt = 100, 300
    dx = 1.0 / nx
    dt = t_end / nt
    r = alpha * dt / (2.0 * dx * dx)
    u = [0.0] * nx
    a = [-r] * nx
    b = [1.0 + 2.0 * r] * nx
    c = [-r] * nx
    a[0] = 0.0
    a[-1] = -2.0 * r
    c[-1] = 0.0
    for _ in range(nt):
        rhs = [0.0] * nx
        rhs[0] = 2.0 * r * 1.0 + (1.0 - 2.0 * r) * u[0] + r * u[1]
        for i in range(1, nx - 1):
            rhs[i] = r * u[i - 1] + (1.0 - 2.0 * r) * u[i] + r * u[i + 1]
        rhs[-1] = 2.0 * r * u[-2] + (1.0 - 2.0 * r) * u[-1]
        u = thomas(a, b, c, rhs)
    idx = int(round(x_probe / dx)) - 1
    t_cn = ti + (ts - ti) * u[idx]
    assert abs(t_cn - t_exact) / t_exact < 5e-4
    assert abs(u[-1]) < 1e-8

    refs = json.loads((Path(__file__).parent / "reference.json").read_text(encoding="utf-8"))
    assert abs(refs[0]["value"] - t_exact) / t_exact < 1e-5
    assert abs(refs[1]["value"] - q_surf) / q_surf < 1e-5
    print("OK", round(t_exact, 4), round(q_surf, 4))


if __name__ == "__main__":
    main()

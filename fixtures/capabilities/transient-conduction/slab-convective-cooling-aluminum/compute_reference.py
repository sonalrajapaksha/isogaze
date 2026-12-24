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
    half_l, k_al, rho, cp, h_conv, ti, tinf, t_end = 0.04, 167.0, 2700.0, 896.0, 2000.0, 450.0, 300.0, 20.0
    alpha = k_al / (rho * cp)
    bi = h_conv * half_l / k_al
    fo = alpha * t_end / (half_l ** 2)

    roots = []
    for n in range(15):
        lo, hi = n * math.pi + 1e-9, n * math.pi + 0.5 * math.pi - 1e-9
        for _ in range(80):
            m = 0.5 * (lo + hi)
            if m * math.tan(m) - bi < 0.0:
                lo = m
            else:
                hi = m
        roots.append(0.5 * (lo + hi))
    th_c = sum((4.0 * math.sin(z) / (2.0 * z + math.sin(2.0 * z))) * math.exp(-(z ** 2) * fo) for z in roots)
    th_s = sum((4.0 * math.sin(z) / (2.0 * z + math.sin(2.0 * z))) * math.exp(-(z ** 2) * fo) * math.cos(z) for z in roots)
    tc = tinf + (ti - tinf) * th_c
    ts = tinf + (ti - tinf) * th_s

    nx, nt = 60, 300
    dx = half_l / nx
    dt = t_end / nt
    r = alpha * dt / (2.0 * dx * dx)
    n_nodes = nx + 1
    u = [1.0] * n_nodes
    a = [-r] * n_nodes
    b = [1.0 + 2.0 * r] * n_nodes
    c = [-r] * n_nodes
    a[0] = 0.0
    c[0] = -2.0 * r
    a[-1] = -2.0 * r
    b[-1] = 1.0 + 2.0 * r * (1.0 + h_conv * dx / k_al)
    c[-1] = 0.0
    for _ in range(nt):
        rhs = [0.0] * n_nodes
        rhs[0] = (1.0 - 2.0 * r) * u[0] + 2.0 * r * u[1]
        for i in range(1, n_nodes - 1):
            rhs[i] = r * u[i - 1] + (1.0 - 2.0 * r) * u[i] + r * u[i + 1]
        rhs[-1] = 2.0 * r * u[-2] + (1.0 - 2.0 * r * (1.0 + h_conv * dx / k_al)) * u[-1]
        u = thomas(a, b, c, rhs)
    assert abs((tinf + (ti - tinf) * u[0]) - tc) / tc < 2e-4
    assert abs((tinf + (ti - tinf) * u[-1]) - ts) / ts < 2e-4

    refs = json.loads((Path(__file__).parent / "reference.json").read_text(encoding="utf-8"))
    assert abs(refs[0]["value"] - tc) / tc < 1e-5
    assert abs(refs[1]["value"] - ts) / ts < 1e-5
    print("OK", round(tc, 4), round(ts, 4))


if __name__ == "__main__":
    main()

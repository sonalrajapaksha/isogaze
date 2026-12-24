import json
import math
from pathlib import Path


def bessel_j0(x):
    term = 1.0
    total = 1.0
    for k in range(1, 50):
        term *= -0.25 * (x ** 2) / (k ** 2)
        total += term
        if abs(term) < 1e-16:
            break
    return total


def bessel_j1(x):
    term = 0.5 * x
    total = term
    for k in range(1, 50):
        term *= -0.25 * (x ** 2) / (k * (k + 1))
        total += term
        if abs(term) < 1e-16:
            break
    return total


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
    radius, k_ti, rho, cp, ti, ts, t_end = 0.0254, 6.7, 4430.0, 526.0, 500.0, 300.0, 60.0
    alpha = k_ti / (rho * cp)
    fo = alpha * t_end / (radius ** 2)

    zeros = []
    x = 2.0
    prev = bessel_j0(x)
    while len(zeros) < 12:
        xn = x + 0.2
        cur = bessel_j0(xn)
        if prev * cur <= 0.0:
            lo, hi, flo = x, xn, prev
            for _ in range(80):
                m = 0.5 * (lo + hi)
                fm = bessel_j0(m)
                if flo * fm <= 0.0:
                    hi = m
                else:
                    lo, flo = m, fm
            zeros.append(0.5 * (lo + hi))
        x, prev = xn, cur
    theta = sum((2.0 / (lam * bessel_j1(lam))) * math.exp(-(lam ** 2) * fo) for lam in zeros)
    t_center = ts + (ti - ts) * theta

    nr, nt = 60, 300
    dr = radius / nr
    dt = t_end / nt
    r_fac = alpha * dt / (2.0 * dr * dr)
    u = [1.0] * nr
    a = [0.0] * nr
    b = [0.0] * nr
    c = [0.0] * nr
    b[0] = 1.0 + 4.0 * r_fac
    c[0] = -4.0 * r_fac
    for i in range(1, nr):
        ri = i * dr
        a[i] = -r_fac * (1.0 - dr / (2.0 * ri))
        b[i] = 1.0 + 2.0 * r_fac
        c[i] = -r_fac * (1.0 + dr / (2.0 * ri))
    c[-1] = 0.0
    for _ in range(nt):
        rhs = [0.0] * nr
        rhs[0] = (1.0 - 4.0 * r_fac) * u[0] + 4.0 * r_fac * u[1]
        for i in range(1, nr - 1):
            ri = i * dr
            rhs[i] = r_fac * (1.0 - dr / (2.0 * ri)) * u[i - 1] + (1.0 - 2.0 * r_fac) * u[i] + r_fac * (1.0 + dr / (2.0 * ri)) * u[i + 1]
        ri = (nr - 1) * dr
        rhs[-1] = r_fac * (1.0 - dr / (2.0 * ri)) * u[-2] + (1.0 - 2.0 * r_fac) * u[-1]
        u = thomas(a, b, c, rhs)
    t_cn = ts + (ti - ts) * u[0]
    assert abs(t_cn - t_center) / t_center < 5e-4

    refs = json.loads((Path(__file__).parent / "reference.json").read_text(encoding="utf-8"))
    assert abs(refs[0]["value"] - t_center) / t_center < 1e-5
    print("OK", round(t_center, 4))


if __name__ == "__main__":
    main()

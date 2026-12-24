import json
from pathlib import Path


def solve_ostrach(pr):
    def integrate(a, b):
        eta_max, n = 6.0, 250
        h = eta_max / n
        y = [0.0, 0.0, a, 1.0, b]
        for _ in range(n):
            def rhs(s):
                f, fp, fpp, th, thp = s
                return [fp, fpp, 2.0 * fp * fp - 3.0 * f * fpp - th, thp, -3.0 * pr * f * thp]
            k1 = rhs(y)
            k2 = rhs([y[i] + 0.5 * h * k1[i] for i in range(5)])
            k3 = rhs([y[i] + 0.5 * h * k2[i] for i in range(5)])
            k4 = rhs([y[i] + h * k3[i] for i in range(5)])
            y = [y[i] + (h / 6.0) * (k1[i] + 2.0 * k2[i] + 2.0 * k3[i] + k4[i]) for i in range(5)]
        return y[1], y[3]

    a, b = 0.45, -1.05
    for _ in range(15):
        r1, r2 = integrate(a, b)
        if abs(r1) < 1e-10 and abs(r2) < 1e-10:
            break
        eps = 1e-6
        r1a, r2a = integrate(a + eps, b)
        r1b, r2b = integrate(a, b + eps)
        j11, j21 = (r1a - r1) / eps, (r2a - r2) / eps
        j12, j22 = (r1b - r1) / eps, (r2b - r2) / eps
        det = j11 * j22 - j12 * j21
        a -= (j22 * r1 - j12 * r2) / det
        b -= (-j21 * r1 + j11 * r2) / det
    return -b


def main():
    pr, ra = 7.0, 1e6
    mthp = solve_ostrach(pr)
    nu_ostrach = (4.0 / 3.0) * mthp * ((ra / (4.0 * pr)) ** 0.25)
    nu_cc = 0.68 + 0.670 * (ra ** 0.25) / ((1.0 + (0.492 / pr) ** (9.0 / 16.0)) ** (4.0 / 9.0))
    assert abs(nu_cc - nu_ostrach) / nu_ostrach < 0.05

    refs = json.loads((Path(__file__).parent / "reference.json").read_text(encoding="utf-8"))
    assert abs(refs[0]["value"] - nu_ostrach) / nu_ostrach < 1e-5
    assert abs(refs[1]["value"] - mthp) / mthp < 1e-5
    print("OK", round(nu_ostrach, 4), "CC=", round(nu_cc, 4))


if __name__ == "__main__":
    main()

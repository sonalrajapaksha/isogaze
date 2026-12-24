import json
from pathlib import Path


def solve_tridiag(n, dx, k_val, qgen, ts):
    a = [-1.0] * (n - 1)
    b = [2.0] * (n - 1)
    c = [-1.0] * (n - 1)
    d = [qgen * (dx ** 2) / k_val] * (n - 1)
    d[0] += ts
    d[-1] += ts
    for i in range(1, n - 1):
        w = a[i] / b[i - 1]
        b[i] -= w * c[i - 1]
        d[i] -= w * d[i - 1]
    x = [0.0] * (n - 1)
    x[-1] = d[-1] / b[-1]
    for i in range(n - 3, -1, -1):
        x[i] = (d[i] - c[i] * x[i + 1]) / b[i]
    return x


def main():
    k_al, qgen, half_l, ts = 167.0, 5e5, 0.04, 320.0
    t_max = ts + qgen * (half_l ** 2) / (2.0 * k_al)
    q_surf = qgen * half_l

    n = 200
    dx = (2.0 * half_l) / n
    fd_t = solve_tridiag(n, dx, k_al, qgen, ts)
    assert abs(max(fd_t) - t_max) / t_max < 1e-10
    assert abs(2.0 * q_surf - qgen * 2.0 * half_l) < 1e-12

    refs = json.loads((Path(__file__).parent / "reference.json").read_text(encoding="utf-8"))
    assert abs(refs[0]["value"] - t_max) / t_max < 1e-6
    assert abs(refs[1]["value"] - q_surf) / q_surf < 1e-6
    print("OK", round(t_max, 4), round(q_surf, 4))


if __name__ == "__main__":
    main()

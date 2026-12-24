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
    ri, ro, nu, sy = 20.0, 40.0, 0.33, 276.0
    ratio = ro / ri
    py = sy * (ratio ** 2 - 1.0) / math.sqrt(3.0 * (ratio ** 4) + (1.0 - 2.0 * nu) ** 2)
    p_col = (2.0 * sy / math.sqrt(3.0)) * math.log(ro / ri)

    sr = -py
    st = py * (ro ** 2 + ri ** 2) / (ro ** 2 - ri ** 2)
    sz = nu * (sr + st)
    vm = math.sqrt(0.5 * ((sr - st) ** 2 + (st - sz) ** 2 + (sz - sr) ** 2))
    assert abs(vm - sy) / sy < 1e-12

    p_col_num = simpson(lambda r: (2.0 * sy / math.sqrt(3.0)) / r, ri, ro, 400)
    assert abs(p_col_num - p_col) / p_col < 1e-9

    refs = json.loads((Path(__file__).parent / "reference.json").read_text(encoding="utf-8"))
    assert abs(refs[0]["value"] - py) / py < 1e-5
    assert abs(refs[1]["value"] - p_col) / p_col < 1e-5
    print("OK", round(py, 4), round(p_col, 4))


if __name__ == "__main__":
    main()

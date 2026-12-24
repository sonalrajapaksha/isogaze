import json
import math
from pathlib import Path


def main():
    half_l, k_val, rho, cp, ti, ts, t_end = 0.0254, 6.7, 4430.0, 526.0, 500.0, 300.0, 60.0
    fo = (k_val / (rho * cp)) * t_end / (half_l ** 2)
    theta = (4.0 / math.pi) * sum(((-1) ** n) / (2 * n + 1) * math.exp(-(((2 * n + 1) * math.pi / 2.0) ** 2) * fo) for n in range(40))
    tc = ts + (ti - ts) * theta
    refs = json.loads((Path(__file__).parent / "reference.json").read_text(encoding="utf-8"))
    assert abs(refs[0]["value"] - tc) / tc < 1e-5
    print("OK", round(tc, 4))


if __name__ == "__main__":
    main()

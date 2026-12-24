import json
import math
from pathlib import Path


def main():
    e_mod, nu, b, t, p0 = 110e9, 0.34, 0.5, 0.005, 10000.0
    d_rig = e_mod * (t ** 3) / (12.0 * (1.0 - nu ** 2))
    lam = (4.0 * (math.pi ** 2) * d_rig / b) / p0
    refs = json.loads((Path(__file__).parent / "reference.json").read_text(encoding="utf-8"))
    assert abs(refs[0]["value"] - lam) / lam < 1e-5
    print("OK", round(lam, 5))


if __name__ == "__main__":
    main()

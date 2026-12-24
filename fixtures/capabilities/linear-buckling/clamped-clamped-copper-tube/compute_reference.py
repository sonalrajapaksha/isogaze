import json
import math
from pathlib import Path


def main():
    e_mod = 117e9
    length = 40.0 * 0.0254
    do, di = 1.0 * 0.0254, 0.8 * 0.0254
    inertia = math.pi * (do ** 4 - di ** 4) / 64.0
    lam = (4.0 * (math.pi ** 2) * e_mod * inertia / (length ** 2)) / 10000.0
    refs = json.loads((Path(__file__).parent / "reference.json").read_text(encoding="utf-8"))
    assert abs(refs[0]["value"] - lam) / lam < 1e-5
    print("OK", round(lam, 5))


if __name__ == "__main__":
    main()

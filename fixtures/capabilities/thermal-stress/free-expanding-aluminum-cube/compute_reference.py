import json
from pathlib import Path


def main():
    alpha, dt, lx = 2.36e-5, 120.0, 100.0
    dlx = alpha * lx * dt
    vol_lin = 3.0 * alpha * dt
    vol_exact = (1.0 + alpha * dt) ** 3 - 1.0
    assert abs(vol_lin - vol_exact) / vol_exact < 0.003

    refs = json.loads((Path(__file__).parent / "reference.json").read_text(encoding="utf-8"))
    assert abs(refs[0]["value"] - dlx) / dlx < 1e-4
    print("OK", round(dlx, 6))


if __name__ == "__main__":
    main()

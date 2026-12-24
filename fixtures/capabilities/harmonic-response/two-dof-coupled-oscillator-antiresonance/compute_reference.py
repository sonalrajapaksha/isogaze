import json
import math
from pathlib import Path


def main():
    m1, k1, c1 = 10.0, 4.0e4, 0.5
    m2, k2, c2 = 1.0, 4.0e3, 0.5
    f0 = 50.0
    omega = math.sqrt(k2 / m2)
    z11 = complex(k1 + k2 - m1 * (omega ** 2), omega * (c1 + c2))
    z12 = complex(-k2, -omega * c2)
    z22 = complex(k2 - m2 * (omega ** 2), omega * c2)
    det = z11 * z22 - z12 * z12
    x1 = (f0 * z22) / det
    x2 = (-f0 * z12) / det

    r1 = z11 * x1 + z12 * x2 - f0
    r2 = z12 * x1 + z22 * x2
    assert abs(r1) < 1e-11 and abs(r2) < 1e-11
    assert abs(abs(x2) - f0 / k2) / (f0 / k2) < 0.01

    refs = json.loads((Path(__file__).parent / "reference.json").read_text(encoding="utf-8"))
    assert abs(refs[0]["value"] - abs(x1)) / abs(x1) < 1e-5
    assert abs(refs[1]["value"] - abs(x2)) / abs(x2) < 1e-5
    print("OK", round(abs(x1), 7), round(abs(x2), 7))


if __name__ == "__main__":
    main()

import json
from pathlib import Path


def main():
    e1, a1, t1 = 141e9, 1.2e-6, 0.001
    e2, a2, t2 = 110e9, 1.9e-5, 0.001
    h, length, dt = t1 + t2, 0.1, 50.0
    m, n = t1 / t2, e1 / e2
    kappa = 6.0 * (a2 - a1) * dt * ((1.0 + m) ** 2) / (h * (3.0 * (1.0 + m) ** 2 + (1.0 + m * n) * (m ** 2 + 1.0 / (m * n))))
    w_tip = 0.5 * kappa * (length ** 2)
    refs = json.loads((Path(__file__).parent / "reference.json").read_text(encoding="utf-8"))
    assert abs(refs[0]["value"] - w_tip) / w_tip < 1e-5
    print("OK", round(w_tip, 7))


if __name__ == "__main__":
    main()

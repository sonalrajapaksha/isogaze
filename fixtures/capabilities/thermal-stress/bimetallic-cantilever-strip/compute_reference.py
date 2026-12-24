import json
from pathlib import Path


def main():
    e1, a1, t1 = 141000.0, 1.2e-6, 1.0
    e2, a2, t2 = 110000.0, 1.9e-5, 1.0
    h = t1 + t2
    length, dt = 100.0, 50.0
    m, n = t1 / t2, e1 / e2
    kappa = 6.0 * (a2 - a1) * dt * ((1.0 + m) ** 2) / (h * (3.0 * (1.0 + m) ** 2 + (1.0 + m * n) * (m ** 2 + 1.0 / (m * n))))
    w_tip = 0.5 * kappa * (length ** 2)

    ea = e1 * t1 + e2 * t2
    es = e1 * (-0.5 * t1 ** 2) + e2 * (0.5 * t2 ** 2)
    ei = e1 * (t1 ** 3 / 3.0) + e2 * (t2 ** 3 / 3.0)
    nt = (e1 * a1 * t1 + e2 * a2 * t2) * dt
    mt = (e1 * a1 * (-0.5 * t1 ** 2) + e2 * a2 * (0.5 * t2 ** 2)) * dt
    det = ea * ei - es * es
    kappa_sec = (ea * mt - es * nt) / det
    assert abs(abs(kappa_sec) - kappa) / kappa < 1e-12

    refs = json.loads((Path(__file__).parent / "reference.json").read_text(encoding="utf-8"))
    assert abs(refs[0]["value"] - kappa) / kappa < 1e-4
    assert abs(refs[1]["value"] - w_tip) / w_tip < 1e-4
    print("OK", round(kappa, 7), round(w_tip, 5))


if __name__ == "__main__":
    main()

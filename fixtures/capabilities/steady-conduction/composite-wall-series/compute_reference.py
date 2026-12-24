import json
from pathlib import Path


def main():
    k1, l1, k2, l2, area = 50.0, 0.05, 0.2, 0.02, 0.1
    t0, t2 = 400.0, 300.0
    q_flux = (t0 - t2) / (l1 / k1 + l2 / k2)
    q_total = q_flux * area
    t_iface = t0 - q_flux * (l1 / k1)
    t_alt = (k1 * t0 / l1 + k2 * t2 / l2) / (k1 / l1 + k2 / l2)
    assert abs(t_iface - t_alt) < 1e-12
    refs = json.loads((Path(__file__).parent / "reference.json").read_text(encoding="utf-8"))
    assert abs(refs[0]["value"] - q_total) / q_total < 1e-6
    assert abs(refs[1]["value"] - t_iface) / t_iface < 1e-6
    print("OK", round(q_total, 4), round(t_iface, 4))


if __name__ == "__main__":
    main()

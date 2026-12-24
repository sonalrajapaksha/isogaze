import json
from pathlib import Path


def main():
    k_al, qgen, half_l, ts, area = 167.0, 5e5, 0.04, 320.0, 0.0016
    t_max = ts + qgen * (half_l ** 2) / (2.0 * k_al)
    q_face = qgen * half_l * area
    assert abs(2.0 * q_face - qgen * (2.0 * half_l * area)) < 1e-12
    refs = json.loads((Path(__file__).parent / "reference.json").read_text(encoding="utf-8"))
    assert abs(refs[0]["value"] - t_max) / t_max < 1e-6
    assert abs(refs[1]["value"] - q_face) / q_face < 1e-6
    print("OK", round(t_max, 4), round(q_face, 4))


if __name__ == "__main__":
    main()

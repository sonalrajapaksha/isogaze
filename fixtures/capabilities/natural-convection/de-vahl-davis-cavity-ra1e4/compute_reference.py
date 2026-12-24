import json
from pathlib import Path


def main():
    pr, ra = 0.71, 10000.0
    nu_ref, u_ref, v_ref = 2.243, 16.178, 19.617
    nu_bp = 0.18 * ((pr / (0.2 + pr)) * ra) ** 0.29
    assert abs(nu_bp - nu_ref) / nu_ref < 0.10

    refs = json.loads((Path(__file__).parent / "reference.json").read_text(encoding="utf-8"))
    assert abs(refs[0]["value"] - nu_ref) < 1e-9
    assert abs(refs[1]["value"] - u_ref) < 1e-9
    assert abs(refs[2]["value"] - v_ref) < 1e-9
    print("OK", nu_ref, "BP=", round(nu_bp, 3))


if __name__ == "__main__":
    main()

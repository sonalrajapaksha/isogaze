import json
import math
from pathlib import Path


def main():
    ra = 1000.0
    nu_ref, u_ref, v_ref = 1.118, 3.649, 3.697
    assert nu_ref > 1.0
    batchelor_v_scale = ra / (72.0 * math.sqrt(3.0))
    assert 0.2 * batchelor_v_scale < v_ref < batchelor_v_scale

    refs = json.loads((Path(__file__).parent / "reference.json").read_text(encoding="utf-8"))
    assert abs(refs[0]["value"] - nu_ref) < 1e-9
    assert abs(refs[1]["value"] - u_ref) < 1e-9
    assert abs(refs[2]["value"] - v_ref) < 1e-9
    print("OK", nu_ref, u_ref, v_ref)


if __name__ == "__main__":
    main()

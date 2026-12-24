import json
import math
from pathlib import Path


def main():
    sy, p_int, ri, ro = 140000000.0, 90000000.0, 0.0254, 0.0508
    p_col = (2.0 * sy / math.sqrt(3.0)) * math.log(ro / ri)
    assert p_int < p_col
    sig_th = (2.0 * sy / math.sqrt(3.0)) - p_int
    refs = json.loads((Path(__file__).parent / "reference.json").read_text(encoding="utf-8"))
    assert abs(refs[0]["value"] - sig_th) / abs(sig_th) < 1e-5
    print("OK", round(sig_th, 2))


if __name__ == "__main__":
    main()

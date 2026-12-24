import json
import math
from pathlib import Path


def main():
    k_c, ri, ro, length, ti, tinf, h = 2.5, 0.03, 0.06, 0.2, 500.0, 300.0, 25.0
    r_cond = math.log(ro / ri) / (0.5 * math.pi * k_c * length)
    r_conv = 1.0 / (0.5 * math.pi * ro * length * h)
    q_sec = (ti - tinf) / (r_cond + r_conv)
    t_out = tinf + q_sec * r_conv
    q_check = 0.5 * math.pi * k_c * length * (ti - t_out) / math.log(ro / ri)
    assert abs(q_check - q_sec) / q_sec < 1e-12
    refs = json.loads((Path(__file__).parent / "reference.json").read_text(encoding="utf-8"))
    assert abs(refs[0]["value"] - q_sec) / q_sec < 1e-6
    assert abs(refs[1]["value"] - t_out) / t_out < 1e-6
    print("OK", round(q_sec, 4), round(t_out, 4))


if __name__ == "__main__":
    main()

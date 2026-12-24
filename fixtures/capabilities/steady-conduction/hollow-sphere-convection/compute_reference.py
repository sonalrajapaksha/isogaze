import json
import math
from pathlib import Path


def main():
    k_cer, ri, ro, ti, tinf, h = 2.5, 0.05, 0.10, 500.0, 300.0, 25.0
    r_cond = (1.0 / ri - 1.0 / ro) / (4.0 * math.pi * k_cer)
    r_conv = 1.0 / (4.0 * math.pi * (ro ** 2) * h)
    q_rate = (ti - tinf) / (r_cond + r_conv)
    t_out = tinf + q_rate * r_conv

    a11, a12, b1 = 1.0 / ri, 1.0, ti
    a21, a22, b2 = h / ro - k_cer / (ro ** 2), h, h * tinf
    det = a11 * a22 - a12 * a21
    c1 = (b1 * a22 - a12 * b2) / det
    c2 = (a11 * b2 - b1 * a21) / det
    t_out_ode = c1 / ro + c2
    q_ode = 4.0 * math.pi * k_cer * c1
    assert abs(t_out - t_out_ode) < 1e-12
    assert abs(q_rate - q_ode) < 1e-12

    refs = json.loads((Path(__file__).parent / "reference.json").read_text(encoding="utf-8"))
    assert abs(refs[0]["value"] - q_rate) / q_rate < 1e-6
    assert abs(refs[1]["value"] - t_out) / t_out < 1e-6
    print("OK", round(q_rate, 4), round(t_out, 4))


if __name__ == "__main__":
    main()

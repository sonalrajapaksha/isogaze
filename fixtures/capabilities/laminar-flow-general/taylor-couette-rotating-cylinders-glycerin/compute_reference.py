import json
import math
from pathlib import Path


def main():
    rho, mu, ri, ro, height, omega = 1200.0, 0.15, 0.04, 0.06, 0.1, 5.0
    torque = 4.0 * math.pi * mu * height * omega * (ri ** 2) * (ro ** 2) / (ro ** 2 - ri ** 2)
    rm = 0.5 * (ri + ro)
    u_mid = (omega * (ri ** 2) / (ro ** 2 - ri ** 2)) * ((ro ** 2) / rm - rm)

    b_coeff = omega * (ri ** 2) * (ro ** 2) / (ro ** 2 - ri ** 2)
    tau_i = 2.0 * mu * b_coeff / (ri ** 2)
    tau_o = 2.0 * mu * b_coeff / (ro ** 2)
    t_inner = 2.0 * math.pi * (ri ** 2) * height * tau_i
    t_outer = 2.0 * math.pi * (ro ** 2) * height * tau_o
    assert abs(t_inner - torque) / torque < 1e-12
    assert abs(t_outer - torque) / torque < 1e-12

    gap = ro - ri
    re_gap = rho * (omega * ri) * gap / mu
    assert re_gap < 100.0

    refs = json.loads((Path(__file__).parent / "reference.json").read_text(encoding="utf-8"))
    assert abs(refs[0]["value"] - torque) / torque < 1e-4
    assert abs(refs[1]["value"] - u_mid) / u_mid < 1e-4
    print("OK", round(torque, 6), round(u_mid, 5))


if __name__ == "__main__":
    main()

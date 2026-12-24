import json
import math
from pathlib import Path


def main():
    k_val, h_val, length, width, thick, tb, tinf = 21.9, 20.0, 0.12, 0.05, 0.004, 400.0, 300.0
    perim = 2.0 * (width + thick)
    area = width * thick
    m = math.sqrt(h_val * perim / (k_val * area))
    t_tip = tinf + (tb - tinf) / math.cosh(m * length)
    q_fin = math.sqrt(h_val * perim * k_val * area) * (tb - tinf) * math.tanh(m * length)
    eff = math.tanh(m * length) / (m * length)
    assert abs(q_fin - eff * h_val * perim * length * (tb - tinf)) / q_fin < 1e-12
    refs = json.loads((Path(__file__).parent / "reference.json").read_text(encoding="utf-8"))
    assert abs(refs[0]["value"] - t_tip) / t_tip < 1e-6
    assert abs(refs[1]["value"] - q_fin) / q_fin < 1e-6
    print("OK", round(t_tip, 4), round(q_fin, 4))


if __name__ == "__main__":
    main()

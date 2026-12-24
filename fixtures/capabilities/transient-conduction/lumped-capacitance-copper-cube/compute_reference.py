import json
import math
from pathlib import Path


def main():
    a, rho, cp, k_cu, h, ti, tinf = 0.02, 8960.0, 385.0, 385.0, 20.0, 500.0, 300.0
    lc = a / 6.0
    assert h * lc / k_cu < 1e-3
    tau = rho * cp * lc / h
    t300 = tinf + (ti - tinf) * math.exp(-300.0 / tau)
    t900 = tinf + (ti - tinf) * math.exp(-900.0 / tau)
    refs = json.loads((Path(__file__).parent / "reference.json").read_text(encoding="utf-8"))
    assert abs(refs[0]["value"] - t300) / t300 < 1e-5
    assert abs(refs[1]["value"] - t900) / t900 < 1e-5
    print("OK", round(t300, 4), round(t900, 4))


if __name__ == "__main__":
    main()

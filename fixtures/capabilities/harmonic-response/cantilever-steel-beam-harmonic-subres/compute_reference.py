import json
import math
from pathlib import Path


def main():
    e_mod, rho, length, width, height, zeta, f0, freq = 210000000000.0, 7850.0, 0.6, 0.02, 0.01, 0.02, 10.0, 19.7275
    area = width * height
    inertia = width * (height ** 3) / 12.0
    w1 = ((1.875104068711961 / length) ** 2) * math.sqrt(e_mod * inertia / (rho * area))
    om = 2.0 * math.pi * freq
    amp = (4.0 * f0 / (rho * area * length)) / abs(w1 ** 2 - om ** 2 + 2j * zeta * w1 * om)
    refs = json.loads((Path(__file__).parent / "reference.json").read_text(encoding="utf-8"))
    assert abs(refs[0]["value"] - amp) / amp < 1e-5
    print("OK", round(amp, 7))


if __name__ == "__main__":
    main()

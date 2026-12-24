import json
import math
from pathlib import Path


def main():
    young_modulus_mpa = 68900.0
    poisson = 0.33
    density_tonne_mm3 = 2.7e-9
    length_mm = 800.0
    width_mm = 20.0
    height_mm = 10.0

    area = width_mm * height_mm
    inertia = width_mm * (height_mm ** 3) / 12.0
    exact = [
        (n ** 2) * math.pi / (2.0 * length_mm ** 2) * math.sqrt(young_modulus_mpa * inertia / (density_tonne_mm3 * area))
        for n in (1, 2)
    ]

    shear_modulus = young_modulus_mpa / (2.0 * (1.0 + poisson))
    kappa = 5.0 / 6.0
    for idx, n in enumerate((1, 2)):
        correction = 1.0 + (n * math.pi / length_mm) ** 2 * (inertia / area) * (1.0 + young_modulus_mpa / (kappa * shear_modulus))
        timo = exact[idx] / math.sqrt(correction)
        assert abs(timo - exact[idx]) / exact[idx] < 0.0025

    assert abs(exact[1] / exact[0] - 4.0) < 1e-12

    ref_path = Path(__file__).parent / "reference.json"
    refs = json.loads(ref_path.read_text(encoding="utf-8"))
    for entry, val in zip(refs, exact):
        assert abs(entry["value"] - val) / val < 1e-6
    print("OK", [round(v, 4) for v in exact])


if __name__ == "__main__":
    main()

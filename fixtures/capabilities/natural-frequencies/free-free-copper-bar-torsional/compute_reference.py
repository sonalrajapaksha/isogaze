import json
import math
from pathlib import Path


def main():
    young_modulus = 117e9
    nu = 0.34
    rho = 8960.0
    shear_modulus = young_modulus / (2.0 * (1.0 + nu))
    length = 15.0 * 0.0254
    cs = math.sqrt(shear_modulus / rho)
    exact = [n * cs / (2.0 * length) for n in (1, 2)]

    n_cells = 1000
    h = length / n_cells
    for idx, n in enumerate((1, 2)):
        fd_f = (2.0 * cs / h) * math.sin(n * math.pi / (2.0 * n_cells)) / (2.0 * math.pi)
        assert abs(fd_f - exact[idx]) / exact[idx] < 1e-5

    assert abs(exact[1] / exact[0] - 2.0) < 1e-12

    ref_path = Path(__file__).parent / "reference.json"
    refs = json.loads(ref_path.read_text(encoding="utf-8"))
    for entry, val in zip(refs, exact):
        assert abs(entry["value"] - val) / val < 1e-6
    print("OK", [round(v, 4) for v in exact])


if __name__ == "__main__":
    main()

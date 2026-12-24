import json
import math
from pathlib import Path


def main():
    e_mod, rho, length = 117e9, 8960.0, 0.381
    c_wave = math.sqrt(e_mod / rho)
    exact = [n * c_wave / (2.0 * length) for n in (1, 2)]
    n_cells = 1000
    h = length / n_cells
    for idx, n in enumerate((1, 2)):
        fd_f = (2.0 * c_wave / h) * math.sin(n * math.pi / (2.0 * n_cells)) / (2.0 * math.pi)
        assert abs(fd_f - exact[idx]) / exact[idx] < 1e-5
    refs = json.loads((Path(__file__).parent / "reference.json").read_text(encoding="utf-8"))
    for entry, val in zip(refs, exact):
        assert abs(entry["value"] - val) / val < 1e-6
    print("OK", [round(v, 4) for v in exact])


if __name__ == "__main__":
    main()

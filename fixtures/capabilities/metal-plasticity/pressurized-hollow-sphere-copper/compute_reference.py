import json
import math
from pathlib import Path


def simpson(func, a, b, n):
    h = (b - a) / n
    total = func(a) + func(b)
    for i in range(1, n):
        total += (4.0 if i % 2 == 1 else 2.0) * func(a + i * h)
    return total * h / 3.0


def main():
    ri, ro, c, sy = 0.0254, 0.0508, 0.0381, 140e6
    py = (2.0 * sy / 3.0) * (1.0 - (ri / ro) ** 3)
    pc = 2.0 * sy * math.log(c / ri) + (2.0 * sy / 3.0) * (1.0 - (c / ro) ** 3)
    pcol = 2.0 * sy * math.log(ro / ri)

    dp_plastic = simpson(lambda r: 2.0 * sy / r, ri, c, 200)
    sr_c_elastic = -(2.0 * sy / 3.0) * (1.0 - (c / ro) ** 3)
    assert abs((dp_plastic - sr_c_elastic) - pc) / pc < 1e-9

    young, poisson = 117e9, 0.34

    def radial(r):
        return -(2.0 * sy / 3.0) * (1.0 - (c / ro) ** 3) - 2.0 * sy * math.log(c / r)

    def elastic_hoop_strain(r):
        return ((1.0 - poisson) * (radial(r) + sy) - poisson * radial(r)) / young

    volume = simpson(lambda r: r * r * (1.0 - 2.0 * poisson) / young * (3.0 * radial(r) + 2.0 * sy), ri, c, 2000)
    inner_movement = (elastic_hoop_strain(c) * c**3 - volume) / ri**2
    integrated = 2.0 * (inner_movement / ri - elastic_hoop_strain(ri))
    formula = 2.0 * (1.0 - poisson) * sy / young * ((c / ri) ** 3 - 1.0)
    assert abs(integrated / formula - 1.0) < 1e-9

    case = json.loads((Path(__file__).parent / "case.json").read_text(encoding="utf-8"))
    loads = [item for item in case["steps"][0]["conditions"] if item["condition"] == "pressure"]
    assert abs(loads[0]["pressure_pa"] / pc - 1.0) < 1e-8

    refs = json.loads((Path(__file__).parent / "reference.json").read_text(encoding="utf-8"))
    assert abs(refs[0]["value"] / formula - 1.0) < 1e-5
    print("OK", round(py, 2), round(pc, 2), round(pcol, 2), formula)


if __name__ == "__main__":
    main()

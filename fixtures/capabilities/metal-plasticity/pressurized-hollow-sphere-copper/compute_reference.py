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

    refs = json.loads((Path(__file__).parent / "reference.json").read_text(encoding="utf-8"))
    assert abs(refs[0]["value"] - py) / py < 1e-5
    assert abs(refs[1]["value"] - pc) / pc < 1e-5
    assert abs(refs[2]["value"] - pcol) / pcol < 1e-5
    print("OK", round(py, 2), round(pc, 2), round(pcol, 2))


if __name__ == "__main__":
    main()

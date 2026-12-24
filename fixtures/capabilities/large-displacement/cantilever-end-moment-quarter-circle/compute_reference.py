import json
import math
from pathlib import Path


def main():
    folder = Path(__file__).parent
    case = json.loads((folder / "case.json").read_text(encoding="utf-8"))
    young = case["materials"][0]["elastic"]["young_modulus_pa"]
    length, width, height = 0.5, 0.015, 0.003
    moment = [c["vector_n_m"] for c in case["steps"][0]["conditions"] if c["condition"] == "moment"][0]
    curvature = -moment[1] / (young * width * height**3 / 12)
    angle = curvature * length
    assert abs(angle / (math.pi / 2) - 1) < 1e-7
    exact = {
        "horizontal": length * (math.sin(angle) / angle - 1),
        "vertical": length * (1 - math.cos(angle)) / angle,
    }
    parts = 20000
    step = length / parts
    along = sum(math.cos(curvature * (k + 0.5) * step) for k in range(parts)) * step - length
    up = sum(math.sin(curvature * (k + 0.5) * step) for k in range(parts)) * step
    assert abs(along / exact["horizontal"] - 1) < 1e-6
    assert abs(up / exact["vertical"] - 1) < 1e-6
    for reference in json.loads((folder / "reference.json").read_text(encoding="utf-8")):
        name = "horizontal" if "horizontal" in reference["quantity"] else "vertical"
        assert abs(reference["value"] / exact[name] - 1) < 1e-5
    print("OK", exact)


if __name__ == "__main__":
    main()

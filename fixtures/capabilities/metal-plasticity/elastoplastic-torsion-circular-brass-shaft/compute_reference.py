import json
import math
from pathlib import Path


folder = Path(__file__).parent
case = json.loads((folder / "case.json").read_text())
mesh = json.loads((folder / "mesh.json").read_text())["solid_cylinder"]
references = json.loads((folder / "reference.json").read_text())
radius, length, fraction = 0.025, 0.1, .8
elastic = case["materials"][0]["elastic"]
shear_modulus = elastic["young_modulus_pa"] / (2 * (1 + elastic["poisson_ratio"]))
yield_stress = case["materials"][0]["plastic"]["curve"][0]["true_stress_pa"]
shear_yield = yield_stress / math.sqrt(3)
core = fraction * radius
twist_rate = shear_yield / (shear_modulus * core)
response = radius * length / 2 * twist_rate
assert math.isclose(references[0]["value"], response, rel_tol=1e-10)
assert math.isclose(mesh["length_m"], 1.25 * length)
assert case["outputs"][0]["point_m"] == [radius, 0., length / 2]
force = next(c["vector_n_m"][2] for c in case["steps"][0]["conditions"] if c["condition"] == "moment")
step = radius / 4000
integral = 2 * math.pi * step * sum(
    r**2 * min(shear_modulus * twist_rate * r, shear_yield)
    for i in range(4000) for r in [(i + .5) * step]
)
assert math.isclose(integral, force, rel_tol=1e-7)
limit = 2 * math.pi * shear_yield * radius**3 / 3
assert math.isclose(force, limit * (1 - fraction**3 / 4), rel_tol=1e-10)
assert math.isclose((4 * (1 - integral / limit))**(1 / 3), fraction, rel_tol=1e-6)
print("OK")

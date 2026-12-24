import json
import math
from pathlib import Path


radius, length, core_fraction = .025, .5, .65
young, poisson, yield_stress = 110e9, .34, 200e6
core = radius * core_fraction
shear_yield = yield_stress / math.sqrt(3)
shear_modulus = young / (2 * (1 + poisson))
response = radius * length / 2 * shear_yield / (shear_modulus * core)
assert math.isclose(shear_modulus * response * core / (radius * length / 2), shear_yield)
step = radius / 4000
torque = 2 * math.pi * step * sum(
    r**2 * shear_yield * min(r / core, 1)
    for i in range(4000) for r in [(i + .5) * step]
)
case = json.loads(Path(__file__).with_name("case.json").read_text())
assert math.isclose(torque, next(c["vector_n_m"] for c in case["steps"][0]["conditions"] if "vector_n_m" in c)[2], rel_tol=1e-7)

reference = json.loads(Path(__file__).with_name("reference.json").read_text())[0]
assert math.isclose(reference["value"], response, rel_tol=1e-9)
print(f"OK {response:.10g}")

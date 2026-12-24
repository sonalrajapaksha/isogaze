import json
import math
from pathlib import Path


inner, front, outer, yield_stress = .0254, .0381, .0508, 140e6
response = yield_stress * (front / outer)**3
step = (front - inner) / 4000
plastic_drop = step * sum(2 * yield_stress / (inner + (i + .5) * step) for i in range(4000))
elastic_drop = (2 / 3) * (yield_stress - response)
case = json.loads(Path(__file__).with_name("case.json").read_text())
assert math.isclose(plastic_drop + elastic_drop, next(c["pressure_pa"] for c in case["steps"][0]["conditions"] if "pressure_pa" in c), rel_tol=1e-7)
assert math.isclose(response * outer**3, yield_stress * front**3)

reference = json.loads(Path(__file__).with_name("reference.json").read_text())[0]
assert math.isclose(reference["value"], response, rel_tol=1e-9)
print(f"OK {response:.10g}")

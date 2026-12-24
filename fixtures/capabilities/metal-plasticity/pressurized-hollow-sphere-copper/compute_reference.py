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

young, poisson = 117e9, .34
radial_at_front = -elastic_drop
radial_at_bore = -plastic_drop - elastic_drop

def elastic_hoop_strain(radial):
    hoop = radial + yield_stress
    return (hoop - poisson * (hoop + radial)) / young

def volumetric_integrand(radius):
    radial = radial_at_front + 2 * yield_stress * math.log(radius / front)
    return radius**2 * (1 - 2 * poisson) * (3 * radial + 2 * yield_stress) / young

displacement_at_front = front * elastic_hoop_strain(radial_at_front)
integral = step * sum(volumetric_integrand(inner + (i + .5) * step) for i in range(4000))
hoop_strain_at_bore = (front**2 * displacement_at_front - integral) / inner**3
strain_check = 2 * (hoop_strain_at_bore - elastic_hoop_strain(radial_at_bore))
closed_form = 2 * (1 - poisson) * yield_stress / young * ((front / inner)**3 - 1)
assert math.isclose(strain_check, closed_form, rel_tol=1e-7)
strain_reference = json.loads(Path(__file__).with_name("reference.json").read_text())[1]
assert math.isclose(strain_reference["value"], closed_form, rel_tol=1e-9)
print(f"OK {closed_form:.10g}")

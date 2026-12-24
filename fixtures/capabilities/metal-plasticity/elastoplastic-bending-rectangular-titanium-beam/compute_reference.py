import json
import math
from pathlib import Path


young, yield_stress = 113.8e9, 880e6
width, height = .02, .04
core = height / 4
curvature = yield_stress / (young * core)
response = curvature * height / 2 - yield_stress / young
assert math.isclose(response, yield_stress / young)
step = height / 2 / 4000
moment = 2 * width * step * sum(
    y * min(young * curvature * y, yield_stress)
    for i in range(4000) for y in [(i + .5) * step]
)
assert math.isclose(moment, 6453.333333, rel_tol=1e-7)
case = json.loads(Path(__file__).with_name("case.json").read_text())
coordinates = json.loads(Path(__file__).with_name("mesh.json").read_text())["block"]
load = {item["region"]:item["displacement_m"][0] for item in case["steps"][0]["conditions"] if item["condition"] == "displacement"}
for line in coordinates["lines"]:
    if line["name"] in load:
        end_offset = (line["at"][1] - .5) * height
        assert math.isclose(load[line["name"]], -curvature * end_offset * coordinates["size_m"][0])

reference = json.loads(Path(__file__).with_name("reference.json").read_text())[0]
assert math.isclose(reference["value"], response, rel_tol=1e-9)
print(f"OK {response:.10g}")

outer_strain = curvature * height / 2
fiber_stress = young * (outer_strain - response)
stress_check = json.loads(Path(__file__).with_name("reference.json").read_text())[1]
assert math.isclose(fiber_stress, stress_check["value"], rel_tol=1e-10)
assert math.isclose(min(young * outer_strain, yield_stress), fiber_stress)
print(f"OK {fiber_stress:.10g}")

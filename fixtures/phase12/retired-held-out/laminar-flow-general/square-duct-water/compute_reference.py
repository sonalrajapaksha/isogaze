import json
import math
from pathlib import Path

viscosity, width, length, pressure = 0.001002, 0.015, 0.5, 1.0
series = sum(math.tanh(n*math.pi/2)/n**5 for n in range(1,200,2))
flow = width**4 / (12 * viscosity) * pressure/length * (1 - 192*series/math.pi**5)
assert abs(2 * pressure/length * width**4 / (viscosity * flow) - 56.908) < .001

refs = json.loads(Path(__file__).with_name("reference.json").read_text())
assert math.isclose(refs[0]["value"], pressure, rel_tol=1e-8)
assert math.isclose(refs[1]["value"], flow, rel_tol=1e-8)
print("OK")

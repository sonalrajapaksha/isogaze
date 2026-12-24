import json
import math
from pathlib import Path

young, density = 193000000000.0, 8000.0
length, width, height = 0.5, 0.018, 0.009
force, damping, frequency = 0.08, 0.028, 25.707445998280413
area = width * height
mass = density * area * length
omega = 2 * math.pi * frequency

def roots(count):
    for i in range(count):
        a, b = (i + .5) * math.pi - .4, (i + .5) * math.pi + .4
        for _ in range(45):
            m = (a + b) / 2
            if (math.cos(a) + 1 / math.cosh(a)) * (math.cos(m) + 1 / math.cosh(m)) <= 0:
                b = m
            else:
                a = m
        yield (a + b) / 2

def response(count):
    return sum(4 * force / mass / (w*w - omega*omega + 2j*damping*w*omega)
        for root in roots(count)
        for w in [(root / length)**2 * math.sqrt(young * height**2 / (12 * density))])

assert abs(response(32) - response(16)) < 1e-5 * abs(response(32))

amplitude = abs(response(32))

reference = json.loads(Path(__file__).with_name("reference.json").read_text())[0]
assert math.isclose(amplitude, reference["value"], rel_tol=1e-9)
print("OK")

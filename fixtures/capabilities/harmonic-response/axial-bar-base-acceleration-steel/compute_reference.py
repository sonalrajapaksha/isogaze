import json
import math
from pathlib import Path


def amplitude(damping):
    young, density, length, acceleration, frequency = 210e9, 7850.0, 1.2, 50.0, 700.0
    speed = math.sqrt(young / density)
    omega = 2 * math.pi * frequency
    total = 0j
    for mode in range(1, 2000):
        beta = (2 * mode - 1) * math.pi / (2 * length)
        natural = beta * speed
        share = 2 / (beta * length)
        at_tip = (-1) ** (mode + 1)
        total += at_tip * share * acceleration / (natural**2 - omega**2 + 2j * damping * natural * omega)
    closed = acceleration / omega**2 * (1 / math.cos(omega * length / speed) - 1)
    return abs(total), closed


def main():
    undamped, closed = amplitude(0.0)
    assert abs(undamped / closed - 1) < 1e-5
    found, _ = amplitude(0.03)
    reference = json.loads((Path(__file__).parent / "reference.json").read_text(encoding="utf-8"))
    assert abs(reference[0]["value"] / found - 1) < 1e-5
    print("OK", found)


if __name__ == "__main__":
    main()

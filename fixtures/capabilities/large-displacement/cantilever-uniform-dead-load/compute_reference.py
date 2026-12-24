import json
import math
from pathlib import Path


def shoot(load, angle, count):
    step = -1 / count
    state = [angle, 0., 0., 0.]

    def derivative(at, current):
        theta, slope = current[:2]
        return slope, -load * (1 - at) * math.cos(theta), math.cos(theta), math.sin(theta)

    for i in range(count):
        x = 1 + i * step
        first = derivative(x, state)
        second = derivative(x + step / 2, [u + step * f / 2 for u, f in zip(state, first)])
        third = derivative(x + step / 2, [u + step * f / 2 for u, f in zip(state, second)])
        fourth = derivative(x + step, [u + step * f for u, f in zip(state, third)])
        state = [u + step * (a + 2*b + 2*c + d) / 6
                 for u, a, b, c, d in zip(state, first, second, third, fourth)]
    return state


def elastica(load):
    low, high = 0., math.pi / 2
    for _ in range(48):
        mid = (low + high) / 2
        if shoot(load, mid, 400)[0] < 0:
            low = mid
        else:
            high = mid
    angle, _, x, z = shoot(load, (low + high)/2, 1600)
    assert abs(angle) < 1e-10
    return -x - 1, -z


def integral_equation(load, count):
    midpoints = [(i + .5) / count for i in range(count)]
    angles = [0.] * count
    for _ in range(80):
        weights = [load * (1 - t) * math.cos(theta) / count for t, theta in zip(midpoints, angles)]
        lower, upper = 0., sum(weights)
        updated = []
        for t, w in zip(midpoints, weights):
            lower += t * w
            upper -= w
            updated.append(lower + t * upper)
        if max(abs(a - b) for a, b in zip(angles, updated)) < 1e-13:
            return sum(map(math.cos, updated)) / count - 1, sum(map(math.sin, updated)) / count
        angles = updated
    raise ArithmeticError("The integral iteration did not converge")


def main():
    folder = Path(__file__).parent
    model = json.loads((folder / "case.json").read_text())
    block = json.loads((folder / "mesh.json").read_text())["block"]
    modulus = model["materials"][0]["elastic"]["young_modulus_pa"]
    length, width, depth = block["size_m"]
    forces = [c["force_n"][2] for c in model["steps"][0]["conditions"] if c["condition"] == "surface_force"]
    assert len(forces) == 2 and forces[0] == forces[1]
    load = sum(forces) * length**2 / (modulus * width * depth**3 / 12)
    refs = json.loads((folder / "reference.json").read_text())
    for entry, exact, independent in zip(refs, elastica(load), integral_equation(load, 4000), strict=True):
        assert abs(exact - independent) < 1e-7
        assert math.isclose(length * exact, entry["value"], rel_tol=1e-9)
    print("OK")


if __name__ == "__main__":
    main()

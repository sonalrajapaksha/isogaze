import json
import math
from pathlib import Path


def tip_state(a, b, tip_angle, n):
    h = -1 / n
    state = (tip_angle, 0., 0., 0.)
    def rhs(x, y):
        angle, curvature = y[:2]
        return curvature, -(a + b*(1 - x)) * math.cos(angle), math.cos(angle), math.sin(angle)
    for i in range(n):
        x = 1 - i / n
        first = rhs(x, state)
        second = rhs(x + h/2, [u + h*k/2 for u, k in zip(state, first)])
        third = rhs(x + h/2, [u + h*k/2 for u, k in zip(state, second)])
        last = rhs(x + h, [u + h*k for u, k in zip(state, third)])
        state = [u + h * (p + 2*q + 2*r + s) / 6
                 for u, p, q, r, s in zip(state, first, second, third, last)]
    return state


def shoot(a, b):
    low, high = -math.pi / 2, 0.
    assert tip_state(a, b, low, 400)[0] < 0 < tip_state(a, b, high, 400)[0]
    for _ in range(48):
        mid = (low + high) / 2
        if tip_state(a, b, mid, 400)[0] > 0:
            high = mid
        else:
            low = mid
    angle, curvature, x, z = tip_state(a, b, (low + high) / 2, 1600)
    assert abs(angle) < 1e-9
    return -x - 1, -z


def collocation(a, b, n):
    x = [(i + .5) / n for i in range(n)]
    theta = [0.] * n
    for _ in range(160):
        weight = [(a + b * (1 - s)) * math.cos(angle) / n for s, angle in zip(x, theta)]
        left = 0.
        right = sum(weight)
        next_theta = []
        for s, part in zip(x, weight):
            left += s * part
            right -= part
            next_theta.append(.5 * (theta[len(next_theta)] + left + s * right))
        if max(abs(v - u) for u, v in zip(theta, next_theta)) < 1e-13:
            return sum(map(math.cos, next_theta)) / n - 1, sum(map(math.sin, next_theta)) / n
        theta = next_theta
    raise ValueError("The load did not reach an equilibrium branch")


def main():
    folder = Path(__file__).parent
    case = json.loads((folder / "case.json").read_text())
    size = json.loads((folder / "mesh.json").read_text())["block"]["size_m"]
    length, width, depth = size
    young = case["materials"][0]["elastic"]["young_modulus_pa"]
    section_rigidity = young * width * depth**3 / 12
    loads = {load["region"]:load["force_n"][2] for load in case["steps"][0]["conditions"]
             if load["condition"] == "surface_force"}
    assert loads["lower"] == loads["upper"]
    a = loads["tip"] * length**2 / section_rigidity
    b = (loads["upper"] + loads["lower"]) * length**2 / section_rigidity
    assert math.isclose(a, -4.) and math.isclose(b, 8.)
    refs = json.loads((folder / "reference.json").read_text())
    for ref, x, check in zip(refs, shoot(a, b), collocation(a, b, 6000), strict=True):
        assert abs(x - check) < 1e-7
        assert math.isclose(ref["value"], length * x, rel_tol=1e-9)
    print("OK")


if __name__ == "__main__":
    main()

import json
from pathlib import Path


def main():
    e1, a1, t1 = 141000000000.0, 1.2e-06, 0.001
    e2, a2, t2 = 110000000000.0, 1.9e-05, 0.001
    h, length, dt = t1 + t2, 0.1, 50
    m, n = t1 / t2, e1 / e2
    kappa = 6.0 * (a2 - a1) * dt * ((1.0 + m) ** 2) / (h * (3.0 * (1.0 + m) ** 2 + (1.0 + m * n) * (m ** 2 + 1.0 / (m * n))))
    w_tip = 0.5 * kappa * (length ** 2)
    refs = json.loads((Path(__file__).parent / "reference.json").read_text(encoding="utf-8"))
    assert abs(refs[0]["value"] - w_tip) / w_tip < 1e-5
    layers = [(e1, a1, 0., t1), (e2, a2, -t2, 0.)]

    def integrate(power, thermal=False):
        return sum(e * (alpha * dt if thermal else 1) * (hi**(power+1)-lo**(power+1))/(power+1)
                   for e, alpha, lo, hi in layers)

    area, first, second = (integrate(i) for i in range(3))
    force, moment = (integrate(i, True) for i in range(2))
    strain = (force * second - moment * first) / (area * second - first**2)
    slope = (area * moment - first * force) / (area * second - first**2)
    assert abs(kappa + slope) < 1e-10
    surface_stress = e1 * (strain + slope*t1 - a1*dt)
    assert abs(refs[1]["value"] / surface_stress - 1) < 1e-5
    print("OK")


if __name__ == "__main__":
    main()

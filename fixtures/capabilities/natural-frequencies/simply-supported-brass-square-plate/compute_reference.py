import json
import math
from pathlib import Path


def rayleigh_plate_frequency(m, n, a, b, d_rigidity, nu, rho, t):
    nx = 40
    ny = 40
    dx = a / nx
    dy = b / ny
    kx = m * math.pi / a
    ky = n * math.pi / b
    strain = 0.0
    kinetic = 0.0
    for i in range(nx):
        x = (i + 0.5) * dx
        sx = math.sin(kx * x)
        cx = math.cos(kx * x)
        for j in range(ny):
            y = (j + 0.5) * dy
            sy = math.sin(ky * y)
            cy = math.cos(ky * y)
            w = sx * sy
            wxx = -(kx ** 2) * w
            wyy = -(ky ** 2) * w
            wxy = kx * ky * cx * cy
            strain += d_rigidity * ((wxx + wyy) ** 2 - 2.0 * (1.0 - nu) * (wxx * wyy - wxy ** 2)) * dx * dy
            kinetic += rho * t * (w ** 2) * dx * dy
    return math.sqrt(strain / kinetic) / (2.0 * math.pi)


def main():
    young_modulus = 110e9
    nu = 0.34
    rho = 8530.0
    a = 0.4
    b = 0.4
    t = 0.004
    d_rigidity = young_modulus * (t ** 3) / (12.0 * (1.0 - nu ** 2))
    exact = [
        (math.pi / 2.0) * math.sqrt(d_rigidity / (rho * t)) * ((m / a) ** 2 + (n / b) ** 2)
        for m, n in ((1, 1), (1, 2))
    ]

    for idx, (m, n) in enumerate(((1, 1), (1, 2))):
        rq = rayleigh_plate_frequency(m, n, a, b, d_rigidity, nu, rho, t)
        assert abs(rq - exact[idx]) / exact[idx] < 1e-10

    assert abs(exact[1] / exact[0] - 2.5) < 1e-12

    ref_path = Path(__file__).parent / "reference.json"
    refs = json.loads(ref_path.read_text(encoding="utf-8"))
    for entry, val in zip(refs, exact):
        assert abs(entry["value"] - val) / val < 1e-6
    print("OK", [round(v, 4) for v in exact])


if __name__ == "__main__":
    main()

import json
import math
from pathlib import Path


def main():
    e_mod, nu, a, b, t = 110e9, 0.34, 0.5, 0.5, 0.005
    d_rig = e_mod * (t ** 3) / (12.0 * (1.0 - nu ** 2))
    nx_cr = 4.0 * (math.pi ** 2) * d_rig / (b ** 2)
    p_tot = nx_cr * b

    nx, ny = 40, 40
    dx, dy = a / nx, b / ny
    kx, ky = math.pi / a, math.pi / b
    u_bend = 0.0
    v_geom = 0.0
    for i in range(nx):
        x = (i + 0.5) * dx
        sx, cx = math.sin(kx * x), math.cos(kx * x)
        for j in range(ny):
            y = (j + 0.5) * dy
            sy, cy = math.sin(ky * y), math.cos(ky * y)
            w = sx * sy
            wxx = -(kx ** 2) * w
            wyy = -(ky ** 2) * w
            wxy = kx * ky * cx * cy
            wx = kx * cx * sy
            u_bend += d_rig * ((wxx + wyy) ** 2 - 2.0 * (1.0 - nu) * (wxx * wyy - wxy ** 2)) * dx * dy
            v_geom += (wx ** 2) * dx * dy
    nx_rayleigh = u_bend / v_geom
    assert abs(nx_rayleigh - nx_cr) / nx_cr < 1e-10

    refs = json.loads((Path(__file__).parent / "reference.json").read_text(encoding="utf-8"))
    assert abs(refs[0]["value"] - nx_cr) / nx_cr < 1e-5
    assert abs(refs[1]["value"] - p_tot) / p_tot < 1e-5
    print("OK", round(nx_cr, 4), round(p_tot, 4))


if __name__ == "__main__":
    main()

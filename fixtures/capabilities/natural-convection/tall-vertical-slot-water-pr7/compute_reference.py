import json
import math
from pathlib import Path


def main():
    g, rho, nu, alpha, beta, dt = 9.81, 998.0, 1.004e-6, 1.43e-7, 2.07e-4, 2.0
    w = 0.25 * 0.0254
    vmax = g * beta * dt * (w ** 2) / (72.0 * math.sqrt(3.0) * nu)
    tau_w = rho * g * beta * dt * w / 12.0
    ra_w = g * beta * dt * (w ** 3) / (nu * alpha)
    assert ra_w < 10000.0

    eps = 1e-8
    v_eps = (g * beta * dt * (w ** 2) / (12.0 * nu)) * (eps / w) * (1.0 - eps / w) * (1.0 - 2.0 * eps / w)
    tau_fd = (rho * nu) * (v_eps / eps)
    assert abs(tau_fd - tau_w) / tau_w < 1e-5

    refs = json.loads((Path(__file__).parent / "reference.json").read_text(encoding="utf-8"))
    assert abs(refs[0]["value"] - vmax) / vmax < 1e-5
    assert abs(refs[1]["value"] - tau_w) / tau_w < 1e-5
    print("OK", round(vmax, 6), round(tau_w, 6))


if __name__ == "__main__":
    main()

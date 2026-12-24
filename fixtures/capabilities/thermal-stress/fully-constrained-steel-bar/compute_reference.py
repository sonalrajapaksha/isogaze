import json
from pathlib import Path


def main():
    e_mod, nu, alpha, dt = 210e9, 0.30, 1.2e-5, 80.0
    sig_xx = -e_mod * alpha * dt
    eps_yy = (1.0 + nu) * alpha * dt

    lam = e_mod * nu / ((1.0 + nu) * (1.0 - 2.0 * nu))
    g_mod = e_mod / (2.0 * (1.0 + nu))
    bulk3 = 3.0 * lam + 2.0 * g_mod
    eps_yy_3d = bulk3 * alpha * dt / (2.0 * lam + 2.0 * g_mod)
    sig_xx_3d = lam * (2.0 * eps_yy_3d) - bulk3 * alpha * dt
    assert abs(eps_yy - eps_yy_3d) < 1e-15
    assert abs(sig_xx - sig_xx_3d) < 1e-4

    refs = json.loads((Path(__file__).parent / "reference.json").read_text(encoding="utf-8"))
    assert abs(refs[0]["value"] - sig_xx) / abs(sig_xx) < 1e-4
    assert abs(refs[1]["value"] / 0.04 - eps_yy) / eps_yy < 1e-4
    print("OK", round(sig_xx, 2), round(eps_yy, 7))


if __name__ == "__main__":
    main()

import json
from pathlib import Path


def main():
    e_mod, sy, h_mod, eps_max = 200e9, 250e6, 2e9, 0.01
    eps_p = (eps_max - sy / e_mod) / (1.0 + h_mod / e_mod)
    sig_max = sy + h_mod * eps_p

    ep = 0.0
    sig = 0.0
    n_steps = 100
    de = eps_max / n_steps
    for _ in range(n_steps):
        sig_trial = sig + e_mod * de
        f_trial = abs(sig_trial) - (sy + h_mod * ep)
        if f_trial > 0.0:
            dep = f_trial / (e_mod + h_mod)
            ep += dep
            sig = sig_trial - (e_mod * dep if sig_trial > 0 else -e_mod * dep)
        else:
            sig = sig_trial
    assert abs(sig - sig_max) / sig_max < 1e-12
    assert abs(ep - eps_p) / eps_p < 1e-12

    refs = json.loads((Path(__file__).parent / "reference.json").read_text(encoding="utf-8"))
    assert abs(refs[0]["value"] - sig_max) / sig_max < 1e-5
    assert abs(refs[1]["value"] - eps_p) / eps_p < 1e-5
    print("OK", round(sig_max, 2), round(eps_p, 7))


if __name__ == "__main__":
    main()

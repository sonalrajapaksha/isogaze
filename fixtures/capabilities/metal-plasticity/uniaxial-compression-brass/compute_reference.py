import json
from pathlib import Path


def main():
    e_mod, sy, h_mod, eps_max, sign = 110000000000.0, 200000000.0, 1200000000.0, 0.008, -1.0
    eps_p = (eps_max - sy / e_mod) / (1.0 + h_mod / e_mod)
    sig_max = sign * (sy + h_mod * eps_p)
    refs = json.loads((Path(__file__).parent / "reference.json").read_text(encoding="utf-8"))
    assert abs(refs[0]["value"] - sig_max) / abs(sig_max) < 1e-5
    assert abs(refs[1]["value"] - eps_p) / eps_p < 1e-5
    print("OK", round(sig_max, 2), round(eps_p, 7))


if __name__ == "__main__":
    main()

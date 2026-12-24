import json
import math
from pathlib import Path


def main():
    e_mpa, area, a, h0 = 110000.0, 100.0, 500.0, 50.0
    l0 = math.hypot(a, h0)

    def load_p(w):
        lw = math.hypot(a, h0 - w)
        return 2.0 * e_mpa * area * ((l0 - lw) / l0) * ((h0 - w) / lw)

    phi = (math.sqrt(5.0) - 1.0) / 2.0
    gl, gr = 0.0, h0
    for _ in range(100):
        m1, m2 = gr - phi * (gr - gl), gl + phi * (gr - gl)
        if load_p(m1) < load_p(m2):
            gl = m1
        else:
            gr = m2
    w_snap = 0.5 * (gl + gr)
    p_snap = load_p(w_snap)
    p_target = 0.5 * p_snap

    lo, hi = 0.0, w_snap
    for _ in range(100):
        mid = 0.5 * (lo + hi)
        if load_p(mid) < p_target:
            lo = mid
        else:
            hi = mid
    w_eq = 0.5 * (lo + hi)

    def potential(w):
        lw = math.hypot(a, h0 - w)
        return e_mpa * area * l0 * (((lw - l0) / l0) ** 2) - p_target * w

    pl, pr = 0.0, w_snap
    for _ in range(100):
        m1, m2 = pr - phi * (pr - pl), pl + phi * (pr - pl)
        if potential(m1) > potential(m2):
            pl = m1
        else:
            pr = m2
    w_energy = 0.5 * (pl + pr)
    assert abs(w_eq - w_energy) < 1e-5

    refs = json.loads((Path(__file__).parent / "reference.json").read_text(encoding="utf-8"))
    assert abs(refs[0]["value"] - w_eq) / w_eq < 1e-5
    assert abs(refs[1]["value"] - p_snap) / p_snap < 1e-5
    print("OK", round(w_eq, 5), round(p_snap, 4))


if __name__ == "__main__":
    main()

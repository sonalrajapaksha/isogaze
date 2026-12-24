import json
from pathlib import Path


def simpson(func, a, b, n):
    h = (b - a) / n
    total = func(a) + func(b)
    for i in range(1, n):
        total += (4.0 if i % 2 == 1 else 2.0) * func(a + i * h)
    return total * h / 3.0


def main():
    e_mod, nu, alpha, dt = 117e9, 0.34, 1.65e-5, 60.0
    thick = 0.25 * 0.0254
    sig_top = -e_mod * alpha * dt / (2.0 * (1.0 - nu))
    moment = e_mod * alpha * dt * (thick ** 2) / (12.0 * (1.0 - nu))

    def sig(z):
        return -e_mod * alpha * dt * (z / thick) / (1.0 - nu)

    assert abs(simpson(sig, -0.5 * thick, 0.5 * thick, 100)) < 1e-4
    m_num = simpson(lambda z: -z * sig(z), -0.5 * thick, 0.5 * thick, 100)
    assert abs(m_num - moment) / moment < 1e-10

    refs = json.loads((Path(__file__).parent / "reference.json").read_text(encoding="utf-8"))
    assert abs(refs[0]["value"] - sig_top) / abs(sig_top) < 1e-4
    assert abs(refs[1]["value"] - moment) / moment < 1e-4
    print("OK", round(sig_top, 2), round(moment, 4))


if __name__ == "__main__":
    main()

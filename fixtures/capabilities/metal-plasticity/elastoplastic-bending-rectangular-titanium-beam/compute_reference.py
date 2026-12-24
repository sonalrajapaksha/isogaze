import json
from pathlib import Path


def simpson(func, a, b, n):
    h = (b - a) / n
    total = func(a) + func(b)
    for i in range(1, n):
        total += (4.0 if i % 2 == 1 else 2.0) * func(a + i * h)
    return total * h / 3.0


def main():
    b, h, sy = 20.0, 40.0, 880.0
    mp = sy * b * (h ** 2) / 4.0
    ye = h / 4.0
    m_partial = mp * (1.0 - (1.0 / 3.0) * ((2.0 * ye / h) ** 2))

    m_el = 2.0 * b * simpson(lambda y: y * sy * (y / ye), 0.0, ye, 100)
    m_pl = 2.0 * b * simpson(lambda y: y * sy, ye, 0.5 * h, 100)
    assert abs((m_el + m_pl) - m_partial) / m_partial < 1e-12

    refs = json.loads((Path(__file__).parent / "reference.json").read_text(encoding="utf-8"))
    assert abs(refs[0]["value"] - m_partial) / m_partial < 1e-5
    assert abs(refs[1]["value"] - mp) / mp < 1e-5
    print("OK", round(m_partial, 2), round(mp, 2))


if __name__ == "__main__":
    main()

import json
import math
from pathlib import Path


def main():
    w, h, k_ti, t_base, dt = 0.3, 0.2, 21.9, 273.15, 100.0
    t_center = t_base + dt * math.sinh(math.pi * (h / 2.0) / w) / math.sinh(math.pi * h / w)
    q_prime = 2.0 * k_ti * dt / math.tanh(math.pi * h / w)

    nx, ny = 30, 20
    grid = [[0.0] * (ny + 1) for _ in range(nx + 1)]
    for i in range(nx + 1):
        grid[i][ny] = dt * math.sin(math.pi * i / nx)
    for _ in range(800):
        for i in range(1, nx):
            for j in range(1, ny):
                grid[i][j] = 0.25 * (grid[i - 1][j] + grid[i + 1][j] + grid[i][j - 1] + grid[i][j + 1])
    t_center_fd = t_base + grid[nx // 2][ny // 2]
    assert abs(t_center_fd - t_center) / t_center < 5e-4

    refs = json.loads((Path(__file__).parent / "reference.json").read_text(encoding="utf-8"))
    assert abs(refs[0]["value"] - t_center) / t_center < 1e-6
    assert abs(refs[1]["value"] - q_prime) / q_prime < 1e-6
    print("OK", round(t_center, 4), round(q_prime, 4))


if __name__ == "__main__":
    main()

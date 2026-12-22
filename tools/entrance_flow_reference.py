#!/usr/bin/env python3
import argparse
import math

import numpy as np
from scipy.linalg import solve_banded

FULLY_DEVELOPED = 64.0
FIRST_STEP = 1e-9
WALL_CLUSTERING = 2.0


def correlation(position):
    start = 3.44 / math.sqrt(position)
    friction = start + (1.25 / (4 * position) + 16 - start) / (1 + 0.00021 / position**2)
    return 4 * position * friction


def boundary_layer_drops(positions, cells=400, growth=1.005):
    faces = np.tanh(WALL_CLUSTERING * np.linspace(0, 1, cells + 1)) / math.tanh(WALL_CLUSTERING)
    centres = (faces[1:] + faces[:-1]) / 2
    areas = (faces[1:] ** 2 - faces[:-1] ** 2) / 2
    diffusion = faces[1:-1] / np.diff(centres)
    wall = 1 / (1 - centres[-1])
    velocity = np.ones(cells)
    pressure = travelled = 0.0
    step = FIRST_STEP
    drops = []
    for target in 4 * np.asarray(positions):
        while travelled < target * (1 - 1e-12):
            advance = min(step, target - travelled)
            trial = velocity.copy()
            for _ in range(20):
                outward = -np.cumsum(areas * (trial - velocity))[:-1] / advance
                diagonal = areas * trial / advance
                diagonal[:-1] += diffusion - outward / 2
                diagonal[1:] += diffusion + outward / 2
                diagonal[-1] += wall
                bands = np.zeros((3, cells))
                bands[0, 1:] = outward / 2 - diffusion
                bands[1] = diagonal
                bands[2, :-1] = -outward / 2 - diffusion
                free = solve_banded((1, 1), bands, areas * trial * velocity / advance)
                forced = solve_banded((1, 1), bands, areas)
                gradient = (free @ areas - 0.5) / (forced @ areas)
                updated = free - gradient * forced
                change = np.abs(updated - trial).max()
                trial = updated
                if change < 1e-11:
                    break
            velocity = trial
            pressure += gradient * advance
            travelled += advance
            step *= growth
        drops.append(-2 * pressure)
    return np.array(drops)


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("reynolds", type=float)
    parser.add_argument("length_over_diameter", type=float)
    parser.add_argument("sections", type=float, nargs="*", default=[1.0, 2.0, 3.0, 5.0])
    arguments = parser.parse_args()
    length = arguments.length_over_diameter
    sections = [section for section in sorted(arguments.sections) if section < length] + [length]
    positions = [section / arguments.reynolds for section in sections]
    drops = boundary_layer_drops(positions)
    print("section/D  drop to outlet: boundary layer, correlation  increment at section")
    for section, position, drop in zip([0.0, *sections[:-1]], [0.0, *positions[:-1]], [0.0, *drops]):
        fitted = correlation(positions[-1]) - (correlation(position) if position else 0.0)
        print(f"{section:9.3f}  {drops[-1] - drop:.4f}  {fitted:.4f}  {drop - FULLY_DEVELOPED * position:.4f}")
    print(f"increment at the outlet {drops[-1] - FULLY_DEVELOPED * positions[-1]:.4f}")


if __name__ == "__main__":
    main()

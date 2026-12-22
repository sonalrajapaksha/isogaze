#!/usr/bin/env python3
import argparse
import itertools

import numpy as np
import scipy.sparse as sparse
import scipy.sparse.linalg as linalg
from numpy.polynomial import legendre


def element_matrices(order):
    interior = np.sort(legendre.Legendre.basis(order).deriv().roots().real)
    nodes = np.concatenate([[-1.0], interior, [1.0]])
    points, weights = legendre.leggauss(order + 1)
    inverse = np.linalg.inv(np.vander(nodes, increasing=True))
    values = np.vander(points, order + 1, increasing=True) @ inverse
    powers = np.array(
        [[k * x ** (k - 1) if k else 0.0 for k in range(order + 1)] for x in points]
    )
    slopes = powers @ inverse
    weighted = weights[:, None]
    return (
        weights @ values,
        values.T @ (weighted * values),
        slopes.T @ (weighted * slopes),
        slopes.T @ (weighted * values),
    )


def tip_deflection(length, width, height, young, poisson, force, order=4, levels=2):
    load, mass, stiffness, mixed = element_matrices(order)
    depth = min(width, height) / 2

    def section(half):
        coarse = list(np.linspace(0, half, max(2, round(2 * half / depth)) + 1))
        last = half - coarse[-2]
        return coarse[:-1] + [half - last * 0.2**k for k in range(1, levels)] + [half]

    axial = [0.0] + [depth * 0.2**k for k in range(levels - 1, -1, -1)]
    while axial[-1] * 2 < 0.8 * length:
        axial.append(axial[-1] * 2)
    axial.append(length)
    grids = [np.array(axial), np.array(section(width / 2)), np.array(section(height / 2))]
    counts = [(len(grid) - 1) * order + 1 for grid in grids]
    size = int(np.prod(counts))
    lame = young * poisson / (1 + poisson) / (1 - 2 * poisson)
    shear = young / 2 / (1 + poisson)
    local = np.arange(order + 1)
    nodes = (order + 1) ** 3
    rows, columns, entries = [], [], []
    vector = np.zeros(3 * size)

    for cell in itertools.product(*(range(len(grid) - 1) for grid in grids)):
        half = [(grid[i + 1] - grid[i]) / 2 for grid, i in zip(grids, cell)]
        x, y, z = (local + i * order for i in cell)
        numbers = (x[:, None, None] * counts[1] + y[None, :, None]) * counts[2] + z
        numbers = numbers.ravel()
        products = {}
        for i, j in itertools.product(range(3), repeat=2):
            factors = [
                stiffness if d == i == j else mixed if d == i else mixed.T if d == j else mass
                for d in range(3)
            ]
            block = np.einsum("il,jm,kn->ijklmn", *factors).reshape(nodes, nodes)
            products[i, j] = block * np.prod(half) / half[i] / half[j]
        laplacian = sum(products[i, i] for i in range(3))
        for i, j in products:
            block = lame * products[i, j] + shear * products[j, i]
            if i == j:
                block = block + shear * laplacian
            rows.append(np.repeat(3 * numbers + i, nodes))
            columns.append(np.tile(3 * numbers + j, nodes))
            entries.append(block.ravel())
        if cell[0] == len(grids[0]) - 2:
            face = numbers.reshape(order + 1, -1)[-1]
            traction = force / (width * height)
            vector[3 * face + 2] += traction * np.outer(load * half[1], load * half[2]).ravel()

    matrix = sparse.csr_matrix(
        (np.concatenate(entries), (np.concatenate(rows), np.concatenate(columns))),
        (3 * size, 3 * size),
    )
    index = np.arange(size)
    along = index // (counts[1] * counts[2])
    across = index // counts[2] % counts[1]
    up = index % counts[2]
    fixed = np.zeros((size, 3), bool)
    fixed[along == 0] = True
    fixed[across == 0, 1] = True
    fixed[up == 0, 0] = True
    fixed[up == 0, 1] = True
    free = ~fixed.ravel()
    motion = linalg.spsolve(
        matrix[free][:, free].tocsc(), vector[free], permc_spec="MMD_AT_PLUS_A"
    )
    return 4 * (vector[free] @ motion) / force


def main():
    parser = argparse.ArgumentParser()
    for name in ("length", "width", "height", "young", "poisson", "force"):
        parser.add_argument(name, type=float)
    parser.add_argument("--order", type=int, default=4)
    parser.add_argument("--levels", type=int, default=2)
    case = parser.parse_args()
    deflection = tip_deflection(**vars(case))
    inertia = case.width * case.height**3 / 12
    bending = case.force * case.length**3 / (3 * case.young * inertia)
    rigidity = case.young / 2 / (1 + case.poisson) * case.width * case.height
    shear = 1.2 * case.force * case.length / rigidity
    print(f"three_dimensional_m {deflection:.9e}")
    print(f"euler_bernoulli_m {bending:.9e}")
    print(f"three_dimensional_over_euler_bernoulli {deflection / bending - 1:+.6%}")
    print(f"timoshenko_over_euler_bernoulli {shear / bending:+.6%}")


main()

import numpy as np
from scipy.sparse import diags, eye, kron
from scipy.sparse.linalg import factorized


def mean_flux(n, rayleigh=2000., pr=.71):
    h = 1/n
    interior = np.s_[1:-1, 1:-1]
    lap = diags([-1., 2., -1.], [-1, 0, 1], shape=(n-1, n-1))
    square = kron(lap, eye(n-1)) + kron(eye(n-1), lap)
    edge = np.zeros((n-1, n-1))
    edge[[0, -1], :] += 2
    edge[:, [0, -1]] += 2
    bending = factorized((square @ square + diags(edge.ravel())).tocsc())
    insulated = diags([-1., 2., -1.], [-1, 0, 1], shape=(n+1, n+1)).tolil()
    insulated[0, 1] = insulated[-1, -2] = -2
    diffusion = factorized((kron(eye(n+1), lap) + kron(insulated, eye(n-1))).tocsc())
    conduction = np.tile(np.linspace(1., 0., n+1), (n+1, 1))
    temperature = conduction.copy()
    psi = np.zeros_like(temperature)
    curl = np.zeros_like(psi)

    def dx(field):
        return (field[:, 2:] - field[:, :-2]) / (2*h)

    def dy(field):
        return (field[2:, :] - field[:-2, :]) / (2*h)

    for iteration in range(500):
        u = dy(psi)[:, 1:-1]
        v = -dx(psi)[1:-1]
        rhs = rayleigh * dx(temperature)[1:-1] - (u*dx(curl)[1:-1] + v*dy(curl)[:, 1:-1])/pr
        target = bending(rhs.ravel()*h**4).reshape(n-1, n-1)
        change = target - psi[interior]
        psi[interior] += .3*change
        curl[interior] = (square @ psi[interior].ravel()).reshape(n-1, n-1)/h**2
        curl[[0,-1], :] = -2*psi[[1,-2], :]/h**2
        curl[:, [0,-1]] = -2*psi[:, [1,-2]]/h**2
        source = np.zeros((n+1, n-1))
        source[1:-1] = -u*dx(temperature)[1:-1] - v*dy(temperature)[:, 1:-1]
        correction = diffusion(source.ravel()*h**2).reshape(n+1, n-1)
        residual = conduction[:, 1:-1] + correction - temperature[:, 1:-1]
        temperature[:, 1:-1] += .3*residual
        if max(abs(change).max(), abs(residual).max()) < 1e-10:
            break
    else:
        raise ValueError("Fixed point did not converge")
    flux = (3*temperature[:, 0] - 4*temperature[:, 1] + temperature[:, 2])/(2*h)
    return (flux[1:-1].sum() + .5*(flux[0]+flux[-1]))*h


if __name__ == "__main__":
    import json
    from pathlib import Path

    coarse, medium, fine = [mean_flux(n) for n in (16, 32, 64)]
    assert abs(fine - medium) < abs(medium - coarse)/3
    estimate = fine + (fine - medium)/3
    ref = json.loads(Path(__file__).with_name("reference.json").read_text())[0]
    assert abs(estimate - ref["value"]) < 1e-8
    print(estimate)

import numpy as np

SCALED_JACOBIAN_LIMIT = 0.2
LARGEST_SKEW = 0.75
GOAL = 1.3
MOST_CELLS = 150_000
SWEEPS = 25
STEPS = (0.3, 0.12, 0.05, 0.02)
EDGES = np.array([[0, 1], [0, 2], [0, 3], [1, 2], [1, 3], [2, 3]])
CORNERS = np.array([[0, 1, 2], [0, 3, 4], [1, 3, 5], [2, 4, 5]])


def scaled_jacobian(cells):
    a, b, c = (cells[..., corner, :] - cells[..., 0, :] for corner in (1, 2, 3))
    determinant = np.sum(np.cross(a, b) * c, axis=-1)
    lengths = np.linalg.norm(
        cells[..., EDGES[:, 0], :] - cells[..., EDGES[:, 1], :], axis=-1
    )
    largest = np.prod(lengths[..., CORNERS], axis=-1).max(axis=-1)
    return determinant / np.maximum(largest, 1e-300)


def skew(cells):
    worst = np.zeros(cells.shape[:-2])
    for corner in range(4):
        edges = [
            cells[..., other, :] - cells[..., corner, :] for other in range(4) if other != corner
        ]
        edges = [edge / np.linalg.norm(edge, axis=-1)[..., None] for edge in edges]
        for first, second in ((0, 1), (1, 2), (2, 0)):
            cosine = np.clip(np.sum(edges[first] * edges[second], axis=-1), -1, 1)
            angle = np.degrees(np.arccos(cosine))
            worst = np.maximum(
                worst, np.where(angle > 60, (angle - 60) / 120, (60 - angle) / 60)
            )
    return worst


def score(cells):
    shape = scaled_jacobian(cells) * np.sqrt(2) / SCALED_JACOBIAN_LIMIT
    return np.minimum(shape, (1 - skew(cells)) / (1 - LARGEST_SKEW))


def directions_in_space():
    steps = np.array(
        [[x, y, z] for x in (-1, 0, 1) for y in (-1, 0, 1) for z in (-1, 0, 1) if x or y or z],
        dtype=float,
    )
    return steps / np.linalg.norm(steps, axis=1)[:, None]


def directions_in_plane(model, face):
    low, high = model.getParametrizationBounds(2, face)
    normal = np.array(model.getNormal(face, [(low[0] + high[0]) / 2, (low[1] + high[1]) / 2]))
    other = [1.0, 0.0, 0.0] if abs(normal[0]) < 0.9 else [0.0, 1.0, 0.0]
    first = np.cross(normal, other)
    first /= np.linalg.norm(first)
    second = np.cross(normal, first)
    turns = np.arange(12) * np.pi / 6
    return np.cos(turns)[:, None] * first + np.sin(turns)[:, None] * second


def movable_nodes(model):
    movable = {int(tag): (directions_in_space(), None) for tag in model.mesh.getNodes(3)[0]}
    for _, face in model.getEntities(2):
        if model.getType(2, face) == "Plane":
            directions = directions_in_plane(model, face)
            for tag in model.mesh.getNodes(2, face)[0]:
                movable[int(tag)] = (directions, (2, face))
    for _, curve in model.getEntities(1):
        if model.getType(1, curve) == "Line":
            low, high = model.getParametrizationBounds(1, curve)
            tangent = np.array(model.getDerivative(1, curve, [(low[0] + high[0]) / 2]))
            tangent /= np.linalg.norm(tangent)
            for tag in model.mesh.getNodes(1, curve)[0]:
                movable[int(tag)] = (np.array([tangent, -tangent]), (1, curve))
    return movable


def improve_cells(model):
    corners = model.mesh.getElementsByType(4)[1].reshape(-1, 4)
    if not len(corners) or len(corners) > MOST_CELLS:
        return 0
    tags, coordinates, _ = model.mesh.getNodes()
    order = np.argsort(tags)
    tags = tags[order]
    points = coordinates.reshape(-1, 3)[order]
    cells = np.searchsorted(tags, corners)
    if score(points[cells]).min() >= 1:
        return 0
    movable = movable_nodes(model)
    by_node = np.argsort(cells.ravel(), kind="stable")
    first = np.searchsorted(cells.ravel()[by_node], np.arange(len(tags) + 1))
    moved = set()
    for _ in range(SWEEPS):
        poor = np.flatnonzero(score(points[cells]) < GOAL)
        improved = False
        for node in np.unique(cells[poor]):
            if int(tags[node]) not in movable:
                continue
            around = cells[by_node[first[node] : first[node + 1]] // 4]
            corner = around == node
            best = score(points[around]).min()
            if best <= 0 or best >= GOAL:
                continue
            distances = np.linalg.norm(points[np.unique(around)] - points[node], axis=1)
            nearest = distances[distances > 0].min()
            for step in STEPS:
                places = points[node] + step * nearest * movable[int(tags[node])][0]
                trials = np.repeat(points[around][None], len(places), axis=0)
                trials[:, corner] = places[:, None, :]
                worst = score(trials).min(axis=1)
                chosen = worst.argmax()
                if worst[chosen] > best + 1e-6:
                    best = worst[chosen]
                    points[node] = places[chosen]
                    moved.add(int(node))
                    improved = True
        if not improved:
            break
    for node in moved:
        tag = int(tags[node])
        entity = movable[tag][1]
        place = [] if entity is None else model.getParametrization(*entity, points[node])
        model.mesh.setNode(tag, points[node], place)
    return len(moved)


TETRAHEDRON_EDGES = ((0, 1), (1, 2), (2, 0), (0, 3), (2, 3), (1, 3))


def curvature_ratio(cells):
    straight = np.sum(
        np.cross(cells[:, 1] - cells[:, 0], cells[:, 2] - cells[:, 0])
        * (cells[:, 3] - cells[:, 0]),
        axis=1,
    )
    samples = list(np.eye(4))
    for first, second in TETRAHEDRON_EDGES:
        middle = np.zeros(4)
        middle[[first, second]] = 0.5
        samples.append(middle)
    smallest = np.ones(len(cells))
    for at in samples:
        along = (4 * at - 1)[None, :, None] * cells[:, :4]
        for index, (first, second) in enumerate(TETRAHEDRON_EDGES):
            along[:, first] += 4 * at[second] * cells[:, 4 + index]
            along[:, second] += 4 * at[first] * cells[:, 4 + index]
        columns = along[:, 1:] - along[:, :1]
        volume = np.sum(np.cross(columns[:, 0], columns[:, 1]) * columns[:, 2], axis=1)
        smallest = np.minimum(smallest, volume / straight)
    return smallest


def meets_limits(model):
    tags, coordinates, _ = model.mesh.getNodes()
    order = np.argsort(tags)
    points = coordinates.reshape(-1, 3)[order]
    nodes = model.mesh.getElementsByType(11)[1].reshape(-1, 10)
    if not len(nodes):
        return False
    cells = points[np.searchsorted(tags[order], nodes)]
    corners = scaled_jacobian(cells[:, :4]) * np.sqrt(2)
    return bool(
        (corners * curvature_ratio(cells)).min() >= SCALED_JACOBIAN_LIMIT
        and skew(cells[:, :4]).max() <= LARGEST_SKEW
    )

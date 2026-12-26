import numpy as np

SCALED_JACOBIAN_LIMIT = 0.2
LARGEST_SKEW = 0.75
SOLVER_LIMITS = (SCALED_JACOBIAN_LIMIT, LARGEST_SKEW)
GOAL = 1.3
MOST_CELLS = 150_000
CELLS_AT_ONCE = 20_000
SWEEPS = 25
STEPS = (0.3, 0.12, 0.05, 0.02)
STRAIGHTENING = (0.25, 0.5, 0.75, *[1.0] * 12)
EDGES = np.array([[0, 1], [0, 2], [0, 3], [1, 2], [1, 3], [2, 3]])
CORNERS = np.array([[0, 1, 2], [0, 3, 4], [1, 3, 5], [2, 4, 5]])


ANGLES = np.array(
    [[0, 1], [1, 2], [2, 0], [0, 3], [3, 4], [4, 0], [1, 3], [3, 5], [5, 1], [2, 4], [4, 5], [5, 2]]
)
TURNS = np.array([1, 1, 1, -1, 1, -1, 1, -1, -1, 1, 1, 1])


def edges_of(cells):
    edges = cells[..., EDGES[:, 1], :] - cells[..., EDGES[:, 0], :]
    return edges, np.sqrt(np.einsum("...i,...i", edges, edges))


def jacobian_from(edges, lengths):
    a, b, c = (np.moveaxis(edges[..., index, :], -1, 0) for index in range(3))
    determinant = (
        (a[1] * b[2] - a[2] * b[1]) * c[0]
        + (a[2] * b[0] - a[0] * b[2]) * c[1]
        + (a[0] * b[1] - a[1] * b[0]) * c[2]
    )
    largest = lengths[..., CORNERS].prod(axis=-1).max(axis=-1)
    return determinant / np.maximum(largest, 1e-300)


def skew_from(edges, lengths):
    units = edges / lengths[..., None]
    cosines = TURNS * np.einsum("...i,...i", units[..., ANGLES[:, 0], :], units[..., ANGLES[:, 1], :])
    widest = np.degrees(np.arccos(np.clip(cosines.min(axis=-1), -1, 1)))
    narrowest = np.degrees(np.arccos(np.clip(cosines.max(axis=-1), -1, 1)))
    return np.maximum(np.maximum((widest - 60) / 120, (60 - narrowest) / 60), 0)


def scaled_jacobian(cells):
    return jacobian_from(*edges_of(cells))


def skew(cells):
    return skew_from(*edges_of(cells))


def score(cells, limits=SOLVER_LIMITS):
    measured = edges_of(cells)
    shape = jacobian_from(*measured) * np.sqrt(2) / limits[0]
    return np.minimum(shape, (1 - skew_from(*measured)) / (1 - limits[1]))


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


def improve_cells(model, limits=SOLVER_LIMITS):
    corners = model.mesh.getElementsByType(4)[1].reshape(-1, 4)
    if not len(corners) or len(corners) > MOST_CELLS:
        return 0
    tags, coordinates, _ = model.mesh.getNodes()
    order = np.argsort(tags)
    tags = tags[order]
    points = coordinates.reshape(-1, 3)[order]
    cells = np.searchsorted(tags, corners)
    if score(points[cells], limits).min() >= 1:
        return 0
    movable = movable_nodes(model)
    by_node = np.argsort(cells.ravel(), kind="stable")
    first = np.searchsorted(cells.ravel()[by_node], np.arange(len(tags) + 1))
    moved = set()
    can_move = np.array([int(tag) in movable for tag in tags])
    waiting = can_move.copy()
    for _ in range(SWEEPS):
        poor = np.flatnonzero(score(points[cells], limits) < GOAL)
        improved = False
        for node in np.unique(cells[poor]):
            if not waiting[node]:
                continue
            waiting[node] = False
            around = cells[by_node[first[node] : first[node + 1]] // 4]
            corner = around == node
            best = score(points[around], limits).min()
            if best <= 0 or best >= GOAL:
                continue
            nearby = np.unique(around)
            distances = np.linalg.norm(points[nearby] - points[node], axis=1)
            nearest = distances[distances > 0].min()
            for step in STEPS:
                places = points[node] + step * nearest * movable[int(tags[node])][0]
                trials = np.repeat(points[around][None], len(places), axis=0)
                trials[:, corner] = places[:, None, :]
                worst = score(trials, limits).min(axis=1)
                chosen = worst.argmax()
                if worst[chosen] > best + 1e-6:
                    best = worst[chosen]
                    points[node] = places[chosen]
                    moved.add(int(node))
                    improved = True
                    waiting[nearby] = can_move[nearby]
        if not improved:
            break
    for node in moved:
        tag = int(tags[node])
        entity = movable[tag][1]
        place = [] if entity is None else model.getParametrization(*entity, points[node])
        model.mesh.setNode(tag, points[node], place)
    return len(moved)


STRAIGHT = 1e-12
TETRAHEDRON_EDGES = ((0, 1), (1, 2), (2, 0), (0, 3), (2, 3), (1, 3))


def curvature_ratio(cells):
    first, second = np.transpose(TETRAHEDRON_EDGES)
    bend = np.abs(cells[:, 4:] - (cells[:, first] + cells[:, second]) / 2).max(axis=(1, 2))
    curved = np.flatnonzero(bend > STRAIGHT * np.ptp(cells[:, :4], axis=1).max(axis=1))
    ratio = np.ones(len(cells))
    if len(curved):
        ratio[curved] = ratio_of_curved(cells[curved])
    return ratio


def curvature_ratio_of(points, cells):
    starts = range(0, max(len(cells), 1), CELLS_AT_ONCE)
    return np.concatenate([curvature_ratio(points[cells[start : start + CELLS_AT_ONCE]]) for start in starts])


def ratio_of_curved(cells):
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


def straight_where_poor(points, cells, limit):
    corners = scaled_jacobian(points[cells[:, :4]]) * np.sqrt(2)
    before = points.copy()
    eligible = cells[corners >= limit]
    scores = corners[corners >= limit]
    poor = eligible[scores * curvature_ratio_of(points, eligible) < limit]
    for fraction in STRAIGHTENING:
        if not len(poor):
            break
        for index, ends in enumerate(TETRAHEDRON_EDGES):
            nodes = poor[:, 4 + index]
            midpoint = points[poor[:, list(ends)]].mean(axis=1)
            points[nodes] = before[nodes] + fraction * (midpoint - before[nodes])
        affected = np.isin(eligible[:, 4:], poor[:, 4:]).any(axis=1)
        adjacent = eligible[affected]
        poor = adjacent[scores[affected] * curvature_ratio_of(points, adjacent) < limit]
    moves = np.linalg.norm(points - before, axis=1)
    moved = np.flatnonzero(moves > 1e-9 * np.ptp(points, axis=0).max())
    return moved, float(moves.max())


def straighten_edges(model, limit):
    tags, coordinates, _ = model.mesh.getNodes()
    order = np.argsort(tags)
    tags = tags[order]
    points = coordinates.reshape(-1, 3)[order]
    cells = np.searchsorted(tags, model.mesh.getElementsByType(11)[1].reshape(-1, 10))
    moved, largest = straight_where_poor(points, cells, limit)
    for node in moved:
        model.mesh.setNode(int(tags[node]), points[node], [])
    return len(moved), largest

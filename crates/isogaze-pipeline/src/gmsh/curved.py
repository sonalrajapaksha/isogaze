CURVED_GOAL = 1.1
CURVED_SWEEPS = 12
MIDDLE_REACH = 0.2


def curved_score(cells, limits=SOLVER_LIMITS):
    straight = score(cells[:, :4], limits)
    shape = scaled_jacobian(cells[:, :4]) * np.sqrt(2) / limits[0]
    ends = np.array(TETRAHEDRON_EDGES)
    first, second = cells[:, ends[:, 0]], cells[:, ends[:, 1]]
    away = np.linalg.norm(cells[:, 4:] - (first + second) / 2, axis=2)
    lengths = np.maximum(np.linalg.norm(second - first, axis=2), 1e-300)
    centred = MIDDLE_REACH / np.maximum((away / lengths).max(axis=1), 1e-300)
    return np.minimum(np.minimum(straight, shape * curvature_ratio(cells)), centred)


def owners_of(model, tags):
    dimension = np.full(len(tags), 3)
    entity = np.zeros(len(tags), dtype=int)
    for kind in (3, 2, 1, 0):
        for _, tag in model.getEntities(kind):
            own = np.searchsorted(tags, model.mesh.getNodes(kind, tag)[0])
            dimension[own] = kind
            entity[own] = tag
    return dimension, entity


def onto(model, dimension, entity, places):
    if dimension == 3 or not len(places):
        return places
    return np.array(model.getClosestPoint(dimension, entity, places.ravel())[0]).reshape(-1, 3)


def directions_at(model, dimension, entity, place):
    if dimension == 3:
        return directions_in_space()
    at = model.getParametrization(dimension, entity, place)
    if dimension == 1:
        tangent = np.array(model.getDerivative(1, entity, at))
        tangent /= max(np.linalg.norm(tangent), 1e-300)
        return np.array([tangent, -tangent])
    normal = np.array(model.getNormal(entity, at))
    first = np.cross(normal, np.eye(3)[np.abs(normal).argmin()])
    first /= max(np.linalg.norm(first), 1e-300)
    turns = np.arange(12) * np.pi / 6
    return np.cos(turns)[:, None] * first + np.sin(turns)[:, None] * np.cross(normal, first)


def middles_beside(around, node):
    found = []
    for index, ends in enumerate(TETRAHEDRON_EDGES):
        found.append(around[(around[:, list(ends)] == node).any(axis=1), 4 + index])
    return np.unique(np.concatenate(found))


def settle_curved_cells(model, limits=SOLVER_LIMITS, *, visits=None):
    tags, coordinates, _ = model.mesh.getNodes()
    order = np.argsort(tags)
    tags = tags[order]
    points = coordinates.reshape(-1, 3)[order]
    cells = np.searchsorted(tags, model.mesh.getElementsByType(11)[1].reshape(-1, 10))
    if not len(cells) or len(cells) > MOST_CELLS:
        return 0
    quality = curved_score(points[cells], limits)
    if quality.min() >= 1:
        return 0
    dimension, entity = owners_of(model, tags)
    members = cells.ravel()
    by_node = np.argsort(members, kind="stable")
    first = np.searchsorted(members[by_node], np.arange(len(tags) + 1))
    is_corner = np.zeros(len(tags), dtype=bool)
    is_corner[cells[:, :4]] = True
    changed = set()
    waiting = dimension > 0
    for _ in range(CURVED_SWEEPS):
        improved = False
        poor = np.unique(cells[quality < CURVED_GOAL])
        for node in poor[np.argsort(~is_corner[poor], kind="stable")]:
            if not waiting[node]:
                continue
            waiting[node] = False
            chosen = by_node[first[node] : first[node + 1]] // 10
            around = cells[chosen]
            best = quality[chosen].min()
            if best >= CURVED_GOAL:
                continue
            if visits == 0:
                improved = False
                break
            if visits is not None:
                visits -= 1
            nearby = np.unique(around)
            distances = np.linalg.norm(points[nearby] - points[node], axis=1)
            nearest = distances[distances > 0].min()
            here = (int(dimension[node]), int(entity[node]))
            steps = nearest * np.array(STEPS)[:, None, None] * directions_at(model, *here, points[node])
            places = onto(model, *here, (points[node] + steps).reshape(-1, 3))
            trials = np.repeat(points[around][None], len(places), axis=0)
            trials[:, around == node] = places[:, None, :]
            middles = middles_beside(around, node) if is_corner[node] else []
            moved = {}
            for middle in middles:
                target = points[middle] + (places - points[node]) / 2
                moved[middle] = onto(model, int(dimension[middle]), int(entity[middle]), target)
                trials[:, around == middle] = moved[middle][:, None, :]
            measured = curved_score(trials.reshape(-1, 10, 3), limits).reshape(len(places), -1)
            winner = measured.min(axis=1).argmax()
            if measured[winner].min() <= best + 1e-3:
                continue
            points[node] = places[winner]
            for middle, options in moved.items():
                points[middle] = options[winner]
            quality[chosen] = measured[winner]
            changed.update([int(node), *map(int, middles)])
            waiting[nearby] = dimension[nearby] > 0
            improved = True
        if not improved or quality.min() >= CURVED_GOAL:
            break
    for node in changed:
        model.mesh.setNode(int(tags[node]), points[node], [])
    return len(changed)

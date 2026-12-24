def improve_interior(mesh):
    import numpy as np

    tags, indices = mesh.getElementsByType(4)
    if not len(tags) or len(tags) > 150000:
        return 0
    node_ids, coordinates, _ = mesh.getNodes()
    order = np.argsort(node_ids)
    ordered = node_ids[order]
    cells = np.searchsorted(ordered, indices.reshape(-1, 4))
    points = coordinates.reshape(-1, 3)[order]
    interior = set(mesh.getNodes(3)[0])
    pairs = np.array([[0, 1], [0, 2], [0, 3], [1, 2], [1, 3], [2, 3]])
    corners = np.array([[0, 1, 2], [0, 3, 4], [1, 3, 5], [2, 4, 5]])
    directions = np.array([[x, y, z] for x in (-1, 0, 1) for y in (-1, 0, 1)
                           for z in (-1, 0, 1) if x or y or z])

    def score(tets):
        a, b, c = (tets[..., i, :] - tets[..., 0, :] for i in (1, 2, 3))
        determinant = np.sum(np.cross(a, b) * c, axis=-1)
        edges = np.linalg.norm(tets[..., pairs[:, 0], :] - tets[..., pairs[:, 1], :], axis=-1)
        denominator = np.prod(edges[..., corners], axis=-1).max(axis=-1)
        return determinant / np.maximum(denominator, 1e-300)

    qualities = mesh.getElementQualities(tags, "minSICN")
    worst = np.argsort(qualities)[:32]
    moved = 0
    visited = set()
    for cell in worst:
        for node in cells[cell]:
            if ordered[node] not in interior or node in visited:
                continue
            visited.add(node)
            incident = cells[(cells == node).any(axis=1)]
            if len(incident) > 128:
                continue
            patch = points[incident]
            quality = score(patch).min()
            if quality <= 0 or quality >= 0.2:
                continue
            original = points[node].copy()
            clearance = np.linalg.norm(points[np.unique(incident)] - original, axis=1)
            scale = clearance[clearance > 0].min()
            for fraction in (0.2, 0.08, 0.03):
                candidates = points[node] + fraction * scale * directions
                trial = np.repeat(patch[None], len(candidates), axis=0)
                trial[:, incident == node] = candidates[:, None, :]
                scores = score(trial).min(axis=1)
                best = scores.argmax()
                if scores[best] > quality:
                    quality = scores[best]
                    points[node] = candidates[best]
                    patch = points[incident]
            if not np.array_equal(original, points[node]):
                mesh.setNode(int(ordered[node]), points[node], [])
                moved += 1
    return moved

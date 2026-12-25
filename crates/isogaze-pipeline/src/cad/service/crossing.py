import numpy

MAXIMUM_PAIRS = 200_000


def touching(meshes, slack):
    meshes = [numpy.asarray(mesh, float).reshape(-1, 3, 3) for mesh in meshes]
    filled = [index for index, mesh in enumerate(meshes) if len(mesh)]
    if not filled:
        return set()
    low = numpy.array([meshes[index].min(axis=(0, 1)) for index in filled])
    high = numpy.array([meshes[index].max(axis=(0, 1)) for index in filled])
    found = set()
    for place, index in enumerate(filled):
        near = numpy.flatnonzero(
            ((low[place + 1 :] <= high[place]) & (high[place + 1 :] >= low[place])).all(axis=1)
        )
        for other in near + place + 1:
            if faces_touch(
                meshes[index],
                meshes[filled[other]],
                numpy.maximum(low[place], low[other]) - slack,
                numpy.minimum(high[place], high[other]) + slack,
                slack,
            ):
                found |= {index, filled[other]}
    return found


def faces_touch(first, second, low, high, slack):
    first, second = (
        mesh[((mesh.min(axis=1) <= high) & (mesh.max(axis=1) >= low)).all(axis=1)]
        for mesh in (first, second)
    )
    if not len(first) or not len(second):
        return False
    rows = max(1, MAXIMUM_PAIRS // len(second))
    return any(
        triangles_touch(first[start : start + rows], second, slack)
        for start in range(0, len(first), rows)
    )


def triangles_touch(first, second, slack):
    low, high = first.min(axis=1), first.max(axis=1)
    other_low, other_high = second.min(axis=1), second.max(axis=1)
    boxes = (low[:, None, 0] <= other_high[None, :, 0]) & (high[:, None, 0] >= other_low[None, :, 0])
    for axis in (1, 2):
        boxes &= low[:, None, axis] <= other_high[None, :, axis]
        boxes &= high[:, None, axis] >= other_low[None, :, axis]
    left, right = numpy.nonzero(boxes)
    if not len(left):
        return False
    a, b = first[left], second[right]
    shared = (numpy.abs(a[:, :, None] - b[:, None]).max(axis=3) <= slack).any(axis=(1, 2))
    a, b = a[~shared], b[~shared]
    if not len(a):
        return False
    edges_a, edges_b = numpy.roll(a, -1, axis=1) - a, numpy.roll(b, -1, axis=1) - b
    normal_a = numpy.cross(edges_a[:, 0], edges_a[:, 1])
    normal_b = numpy.cross(edges_b[:, 0], edges_b[:, 1])
    flat = overlap(normal_a[:, None], a, b)[:, 0] <= slack
    flat &= numpy.abs(
        numpy.einsum("nij,nj->ni", b - a[:, :1], unit(normal_a))
    ).max(axis=1) <= slack
    across = numpy.concatenate(
        [
            normal_a[:, None],
            normal_b[:, None],
            numpy.cross(edges_a[:, :, None], edges_b[:, None]).reshape(-1, 9, 3),
        ],
        axis=1,
    )
    within = numpy.concatenate(
        [numpy.cross(normal_a[:, None], edges_a), numpy.cross(normal_a[:, None], edges_b)], axis=1
    )
    crossing = (overlap(across, a, b) > slack).all(axis=1)
    covering = (overlap(within, a, b) > slack).all(axis=1)
    return bool((numpy.where(flat, covering, crossing)).any())


def unit(vectors):
    size = numpy.linalg.norm(vectors, axis=-1, keepdims=True)
    return numpy.divide(vectors, size, out=numpy.zeros_like(vectors), where=size > 0)


def overlap(axes, a, b):
    lengths = numpy.linalg.norm(axes, axis=-1)
    axes = unit(axes)
    on_a, on_b = (numpy.einsum("nij,nkj->nik", axes, points) for points in (a, b))
    depth = numpy.minimum(
        on_a.max(axis=2) - on_b.min(axis=2), on_b.max(axis=2) - on_a.min(axis=2)
    )
    return numpy.where(lengths > 0, depth, numpy.inf)

regions = {}


def ig_faces(value):
    return [value] if isinstance(value, Face) else list(value)


def ig_round(vector):
    return tuple(round(value, 3) + 0.0 for value in vector)


def ig_surface(face):
    kind = face.geom_type.name.lower()
    if face.geom_type == GeomType.PLANE:
        normal = face.normal_at()
        side = ig_round(normal)
        return (kind, side, round(normal.dot(face.center()), 3) + 0.0), f"{kind}{side}"
    if face.geom_type == GeomType.CYLINDER:
        axis = face.axis_of_rotation
        along = axis.direction
        if ig_round(along) < ig_round(along * -1):
            along = along * -1
        base = axis.position - along * axis.position.dot(along)
        arm = face.vertices()[0].center() - base
        radius = (arm - along * arm.dot(along)).length
        return (kind, ig_round(along), ig_round(base), round(radius, 3)), kind
    return (kind, ig_round(face.center()), round(face.area, 3)), kind


def ig_origins():
    made = {}
    for name, shape in ig_history:
        if shape is None:
            continue
        for face in shape.faces():
            key, side = ig_surface(face)
            made.setdefault(key, f"from:{name}/{side}")
    for face in part.faces():
        regions.setdefault(made[ig_surface(face)[0]], []).append(face)


if part is None:
    raise ValueError("no feature has made a shape yet. Set the variable part")
ig_origins()

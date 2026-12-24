def ig_loops(points, curves):
    points = [tuple(point) for point in points]
    edges = []
    circles = []
    for curve in curves:
        kind, value = next(iter(curve.items()))
        if kind == "line":
            edges.append(Line(*(points[at] for at in value)))
        elif kind == "arc":
            edges.append(ThreePointArc(*(points[at] for at in value)))
        else:
            centre = points[value["center"]]
            circles.append(Pos(*centre) * Circle(value["radius_mm"]).face())
    wires = Wire.combine(edges) if edges else []
    return sorted([Face(wire) for wire in wires] + circles, key=lambda face: -face.area)


def ig_profile(points, curves):
    profile = None
    for face in ig_loops(points, curves):
        if profile is None:
            profile = Sketch() + face
        elif (profile & face) and (profile & face).area > face.area * 0.999:
            profile = profile - face
        else:
            profile = profile + face
    return profile


def ig_region_plane(name, faces):
    wanted = f"the sketch needs one flat face, but region {name}"
    if len(faces) != 1:
        raise ValueError(f"{wanted} has {len(faces)} faces")
    if faces[0].geom_type != GeomType.PLANE:
        raise ValueError(f"{wanted} is not flat")
    return Plane(faces[0])


def ig_sketch(part, plane, points, curves, operation):
    profile = plane * ig_profile([tuple(point) for point in points], curves)
    kind, size = next(iter(operation.items()))
    if kind == "cut_mm":
        if part is None:
            raise ValueError("the sketch cuts, but there is no part to cut yet")
        return part - extrude(profile, amount=-size)
    if kind == "revolve_degrees":
        solid = revolve(profile, axis=Axis(plane.origin, plane.y_dir), revolution_arc=size)
    else:
        solid = extrude(profile, amount=size)
    return solid if part is None else part + solid
